//! Pure-Rust audio metadata engine powered by `lofty`.

use std::fs::{self, File};
use std::io::BufReader;
use std::path::Path;

use lofty::ape::{ApeItem, ApeTag};
use lofty::config::{ParseOptions as LoftyParseOptions, WriteOptions as LoftyWriteOptions};
use lofty::file::{AudioFile as LoftyAudioFile, FileType, TaggedFile, TaggedFileExt};
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::probe::Probe;
use lofty::tag::{ItemKey, ItemValue, Tag, TagExt, TagItem, TagType};
use musictag_core::{
    Artwork, ArtworkType, AudioFile, AudioFormat, AudioProperties, CoreError, CustomField,
    DiscNumber, DiskSnapshot, FileId, FormatCapabilities, Id3v2Version, MetadataReader,
    MetadataWriter, MusicBrainzIds, ReadOptions, ReleaseDate, TagFormat, TrackMetadata,
    TrackNumber, WriteOptions,
};
use tempfile::NamedTempFile;

use crate::artwork::inspect_dimensions;
use crate::capabilities::format_capabilities;
use crate::snapshot::{capture_snapshot, resolve_target_path, verify_snapshot_unchanged};

/// Primary `lofty`-backed implementation of [`MetadataReader`] and [`MetadataWriter`].
#[derive(Debug, Default, Clone, Copy)]
pub struct LoftyMetadataEngine;

impl LoftyMetadataEngine {
    /// Creates a new [`LoftyMetadataEngine`].
    pub const fn new() -> Self {
        Self
    }
}

impl MetadataReader for LoftyMetadataEngine {
    fn probe_format(&self, path: &Path) -> Result<AudioFormat, CoreError> {
        let probe = Probe::open(path).map_err(|err| CoreError::Filesystem {
            path: path.to_path_buf(),
            message: format!("failed to open file for probing: {err}"),
        })?;
        let guessed = probe
            .guess_file_type()
            .map_err(|err| CoreError::MetadataBackend {
                path: path.to_path_buf(),
                message: format!("failed to inspect file header: {err}"),
            })?;

        Ok(guessed
            .file_type()
            .map_or(AudioFormat::Unknown, |ft| map_file_type(ft, path)))
    }

    fn capabilities(&self, format: AudioFormat) -> FormatCapabilities {
        format_capabilities(format)
    }

    fn read_file(&self, id: FileId, path: &Path) -> Result<AudioFile, CoreError> {
        self.read_file_with_options(id, path, None, ReadOptions::full())
    }

    fn read_file_with_options(
        &self,
        id: FileId,
        path: &Path,
        pre_snapshot: Option<DiskSnapshot>,
        options: ReadOptions,
    ) -> Result<AudioFile, CoreError> {
        let snapshot = match pre_snapshot {
            Some(snap) => snap,
            None => capture_snapshot(path)?,
        };
        let tagged = open_tagged_file_buffered(path, options)?;

        let format = map_file_type(tagged.file_type(), path);
        let properties = if options.read_properties {
            extract_properties(&tagged, format)
        } else {
            AudioProperties::default()
        };
        let active_tag = tagged.primary_tag().or_else(|| tagged.first_tag());
        let tag_format = active_tag.map(|tag| map_tag_type(tag.tag_type()));
        let mut metadata = active_tag.map_or_else(TrackMetadata::default, extract_metadata);
        if !options.read_cover_art {
            metadata.artworks.clear();
        }

        Ok(AudioFile::new(
            id,
            path.to_path_buf(),
            format,
            tag_format,
            properties,
            metadata,
            snapshot,
        )
        .with_artwork_loaded(options.read_cover_art))
    }

    fn read_artworks(&self, path: &Path) -> Result<Vec<Artwork>, CoreError> {
        let opts = ReadOptions {
            read_cover_art: true,
            read_properties: false,
            buffer_size_bytes: 128 * 1024,
        };
        let tagged = open_tagged_file_buffered(path, opts)?;
        let active_tag = tagged.primary_tag().or_else(|| tagged.first_tag());
        Ok(active_tag.map_or_else(Vec::new, |tag| extract_metadata(tag).artworks))
    }
}

impl MetadataWriter for LoftyMetadataEngine {
    fn write_file(
        &self,
        path: &Path,
        metadata: &TrackMetadata,
        expected_snapshot: &DiskSnapshot,
        options: &WriteOptions,
    ) -> Result<DiskSnapshot, CoreError> {
        let target_path = resolve_target_path(path)?;
        let orig_fs_meta = fs::metadata(&target_path).map_err(|err| CoreError::Filesystem {
            path: target_path.clone(),
            message: format!("failed to inspect destination file: {err}"),
        })?;

        if orig_fs_meta.permissions().readonly() {
            return Err(CoreError::ReadOnlyFile { path: target_path });
        }

        if !options.force_overwrite_external_changes {
            verify_snapshot_unchanged(&target_path, expected_snapshot)?;
        }

        let parent_dir = target_path.parent().ok_or_else(|| CoreError::Filesystem {
            path: target_path.clone(),
            message: "cannot determine parent directory for atomic write".to_owned(),
        })?;

        let orig_permissions = orig_fs_meta.permissions();
        let orig_mtime = orig_fs_meta.modified().ok();
        let (temp_file, staged_on_local_tmp) = prepare_stage_file(parent_dir, &target_path)?;

        let mut tagged = open_tagged_file_with_hint(temp_file.path(), &target_path)?;
        let format = map_file_type(tagged.file_type(), &target_path);
        let caps = format_capabilities(format);
        if !caps.can_write {
            return Err(CoreError::UnsupportedFormat {
                path: target_path,
                reason: format!("writing metadata to {format} is not supported"),
            });
        }

        let primary_type = tagged.primary_tag_type();
        if !options.preserve_unknown_fields {
            tagged.remove(primary_type);
        }
        if tagged.tag(primary_type).is_none() {
            tagged.insert_tag(Tag::new(primary_type));
        }

        if let Some(tag) = tagged.tag_mut(primary_type) {
            apply_metadata_to_tag(tag, metadata, &caps);
        }

        if tagged.file_type() == FileType::Mpeg && options.write_id3v1 {
            if tagged.tag(TagType::Id3v1).is_none() {
                tagged.insert_tag(Tag::new(TagType::Id3v1));
            }
            if let Some(id3v1) = tagged.tag_mut(TagType::Id3v1) {
                apply_id3v1_metadata(id3v1, metadata);
            }
        }

        let mut lofty_opts = LoftyWriteOptions::new();
        lofty_opts.use_id3v23(matches!(options.id3v2_version, Id3v2Version::V23));

        if primary_type == TagType::Ape {
            save_ape_tag_with_extras(
                &tagged,
                metadata,
                temp_file.path(),
                &target_path,
                lofty_opts,
            )?;
        } else {
            tagged
                .save_to_path(temp_file.path(), lofty_opts)
                .map_err(|err| CoreError::MetadataBackend {
                    path: target_path.clone(),
                    message: format!("failed to encode metadata tags: {err}"),
                })?;
        }

        if staged_on_local_tmp {
            commit_local_stage_to_target(
                temp_file.path(),
                parent_dir,
                &target_path,
                orig_permissions,
                orig_mtime,
                options.preserve_mtime,
            )?;
        } else {
            finalize_staged_file(
                temp_file,
                &target_path,
                orig_permissions,
                orig_mtime,
                options.preserve_mtime,
            )?;
        }

        tracing::debug!(path = %target_path.display(), %format, "atomically saved audio metadata");
        capture_snapshot(&target_path)
    }
}

/// Stages `target_path` either in a sibling temp file (local POSIX filesystems) or on local
/// temporary storage (GVFS / FUSE / SMB shares where `gvfsd-fuse` rejects `O_RDWR` / `fchmod`
/// with `EOPNOTSUPP`). Returns `(temp_file, staged_on_local_tmp)`.
fn prepare_stage_file(
    parent_dir: &Path,
    target_path: &Path,
) -> Result<(NamedTempFile, bool), CoreError> {
    if is_gvfs_or_virtual_mount(target_path) {
        return Ok((create_local_stage_file(target_path)?, true));
    }
    match stage_sibling_file(parent_dir, target_path) {
        Ok(tf) => Ok((tf, false)),
        Err(err) if is_unsupported_fs_error(&err) => {
            Ok((create_local_stage_file(target_path)?, true))
        }
        Err(err) => Err(CoreError::Filesystem {
            path: target_path.to_path_buf(),
            message: format!("failed to stage audio file for atomic write: {err}"),
        }),
    }
}

fn is_gvfs_or_virtual_mount(path: &Path) -> bool {
    let s = path.to_string_lossy();
    s.contains("/gvfs/") || s.contains("/.gvfs/")
}

fn is_unsupported_fs_error(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::Unsupported
        || matches!(err.raw_os_error(), Some(95 | 38 | 18 | 22))
}

fn copy_file_contents(src: &Path, dst: &Path) -> Result<(), std::io::Error> {
    let mut reader = BufReader::with_capacity(128 * 1024, File::open(src)?);
    let mut writer = std::io::BufWriter::with_capacity(128 * 1024, File::create(dst)?);
    std::io::copy(&mut reader, &mut writer)?;
    std::io::Write::flush(&mut writer)?;
    Ok(())
}

fn stage_sibling_file(
    parent_dir: &Path,
    target_path: &Path,
) -> Result<NamedTempFile, std::io::Error> {
    let temp_file = NamedTempFile::new_in(parent_dir)?;
    copy_file_contents(target_path, temp_file.path())?;
    Ok(temp_file)
}

fn create_local_stage_file(target_path: &Path) -> Result<NamedTempFile, CoreError> {
    let temp_file = NamedTempFile::new().map_err(|err| CoreError::Filesystem {
        path: target_path.to_path_buf(),
        message: format!("failed to create local staging file: {err}"),
    })?;
    copy_file_contents(target_path, temp_file.path()).map_err(|err| CoreError::Filesystem {
        path: target_path.to_path_buf(),
        message: format!("failed to read audio file into local staging: {err}"),
    })?;
    Ok(temp_file)
}

/// Commits a verified locally-staged audio file back to a GVFS / SMB / FUSE destination.
///
/// First attempts a write-only sibling temp file + rename on the share; if the remote FUSE
/// backend refuses temp creation or overwrite-rename (`EOPNOTSUPP` / `EEXIST`), writes
/// sequentially directly to `target_path` from the verified local copy.
fn commit_local_stage_to_target(
    local_staged: &Path,
    parent_dir: &Path,
    target_path: &Path,
    orig_permissions: fs::Permissions,
    orig_mtime: Option<std::time::SystemTime>,
    preserve_mtime: bool,
) -> Result<(), CoreError> {
    let sibling_name = format!(
        ".musictag-tmp-{}-{}.part",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    );
    let sibling_path = parent_dir.join(sibling_name);

    let committed_via_rename = copy_file_contents(local_staged, &sibling_path).is_ok()
        && fs::rename(&sibling_path, target_path).is_ok();
    if !committed_via_rename {
        let _ = fs::remove_file(&sibling_path);
        copy_file_contents(local_staged, target_path).map_err(|err| CoreError::Filesystem {
            path: target_path.to_path_buf(),
            message: format!("failed to write updated audio file to share: {err}"),
        })?;
    }

    // Best-effort metadata preservation on remote/FUSE shares (GVFS SMB often returns EOPNOTSUPP).
    let _ = fs::set_permissions(target_path, orig_permissions);
    if preserve_mtime
        && let Some(mtime) = orig_mtime
        && let Ok(file) = File::options().write(true).open(target_path)
    {
        let _ = file.set_modified(mtime);
    }

    Ok(())
}

fn finalize_staged_file(
    temp_file: NamedTempFile,
    target_path: &Path,
    orig_permissions: fs::Permissions,
    orig_mtime: Option<std::time::SystemTime>,
    preserve_mtime: bool,
) -> Result<(), CoreError> {
    if let Err(err) = fs::set_permissions(temp_file.path(), orig_permissions)
        && !is_unsupported_fs_error(&err)
    {
        return Err(CoreError::Filesystem {
            path: target_path.to_path_buf(),
            message: format!("failed to preserve file permissions: {err}"),
        });
    }

    if preserve_mtime
        && let Some(mtime) = orig_mtime
        && let Err(err) = temp_file.as_file().set_modified(mtime)
        && !is_unsupported_fs_error(&err)
    {
        return Err(CoreError::Filesystem {
            path: target_path.to_path_buf(),
            message: format!("failed to restore modification timestamp: {err}"),
        });
    }

    if let Err(err) = temp_file.as_file().sync_all()
        && !is_unsupported_fs_error(&err)
    {
        return Err(CoreError::Filesystem {
            path: target_path.to_path_buf(),
            message: format!("failed to flush staged file to disk: {err}"),
        });
    }

    temp_file
        .persist(target_path)
        .map_err(|err| CoreError::Filesystem {
            path: target_path.to_path_buf(),
            message: format!("atomic rename over target failed: {}", err.error),
        })?;

    Ok(())
}

/// Saves an APEv2 tag via concrete [`ApeTag`] so binary cover art items and `"BPM"`
/// are encoded cleanly alongside preserved companion items.
fn save_ape_tag_with_extras(
    tagged: &TaggedFile,
    metadata: &TrackMetadata,
    staged_path: &Path,
    target_path: &Path,
    lofty_opts: LoftyWriteOptions,
) -> Result<(), CoreError> {
    let mut ape_tag: ApeTag = tagged
        .tag(TagType::Ape)
        .cloned()
        .map_or_else(ApeTag::default, Into::into);

    // Clear stale cover art entries that may have survived in the companion tag before re-applying.
    let stale_cover_keys: Vec<String> = (&ape_tag)
        .into_iter()
        .map(|item| item.key().to_owned())
        .filter(|k| k.to_ascii_lowercase().starts_with("cover art"))
        .collect();
    for key in stale_cover_keys {
        ape_tag.remove(&key);
    }

    for art in &metadata.artworks {
        if art.data.is_empty() {
            continue;
        }
        let pic_type = map_artwork_type_to_lofty(art.artwork_type);
        if let Some(ape_key) = pic_type.as_ape_key() {
            let mime = if art.mime_type.is_empty() {
                MimeType::from_str(art.detected_format().mime_type())
            } else {
                MimeType::from_str(&art.mime_type)
            };
            let mut builder = Picture::unchecked(art.data.clone())
                .pic_type(pic_type)
                .mime_type(mime);
            if !art.description.is_empty() {
                builder = builder.description(art.description.clone());
            }
            let pic = builder.build();
            if let Ok(item) =
                ApeItem::new(ape_key.to_owned(), ItemValue::Binary(pic.as_ape_bytes()))
            {
                ape_tag.insert(item);
            }
        }
    }

    ape_tag.remove("BPM");
    if let Some(bpm) = metadata.bpm
        && let Ok(item) = ApeItem::new("BPM".to_owned(), ItemValue::Text(bpm.to_string()))
    {
        ape_tag.insert(item);
    }

    ape_tag
        .save_to_path(staged_path, lofty_opts)
        .map_err(|err| CoreError::MetadataBackend {
            path: target_path.to_path_buf(),
            message: format!("failed to encode APEv2 metadata tag: {err}"),
        })
}

fn open_tagged_file_buffered(path: &Path, options: ReadOptions) -> Result<TaggedFile, CoreError> {
    let file = File::open(path).map_err(|err| CoreError::Filesystem {
        path: path.to_path_buf(),
        message: format!("failed to open audio file: {err}"),
    })?;
    let buf_cap = options.buffer_size_bytes.max(8 * 1024);
    let reader = BufReader::with_capacity(buf_cap, file);
    let parse_opts = LoftyParseOptions::new()
        .read_cover_art(options.read_cover_art)
        .read_properties(options.read_properties);

    let mut guessed = Probe::new(reader)
        .options(parse_opts)
        .guess_file_type()
        .map_err(|err| CoreError::MetadataBackend {
            path: path.to_path_buf(),
            message: format!("failed to detect audio format: {err}"),
        })?;

    if guessed.file_type().is_none()
        && let Some(ext) = path.extension().and_then(|e| e.to_str())
        && let Some(ft) = FileType::from_ext(ext)
    {
        guessed = guessed.set_file_type(ft);
    }

    if guessed.file_type().is_none() {
        return Err(CoreError::UnsupportedFormat {
            path: path.to_path_buf(),
            reason: "unrecognized or unsupported audio container".to_owned(),
        });
    }
    guessed.read().map_err(|err| CoreError::MetadataBackend {
        path: path.to_path_buf(),
        message: format!("failed to parse audio file metadata: {err}"),
    })
}

fn open_tagged_file_with_hint(
    staged_path: &Path,
    original_path: &Path,
) -> Result<TaggedFile, CoreError> {
    let probe = Probe::open(staged_path).map_err(|err| CoreError::Filesystem {
        path: original_path.to_path_buf(),
        message: format!("failed to open staged audio file: {err}"),
    })?;
    let mut guessed = probe
        .guess_file_type()
        .map_err(|err| CoreError::MetadataBackend {
            path: original_path.to_path_buf(),
            message: format!("failed to detect staged audio format: {err}"),
        })?;

    // If a sibling temp file lacks an extension and magic-byte probing fell back to None
    // (e.g. extension-only container hints), fall back to original file extension.
    if guessed.file_type().is_none()
        && let Some(ext) = original_path.extension().and_then(|e| e.to_str())
        && let Some(ft) = FileType::from_ext(ext)
    {
        guessed = guessed.set_file_type(ft);
    }

    if guessed.file_type().is_none() {
        return Err(CoreError::UnsupportedFormat {
            path: original_path.to_path_buf(),
            reason: "unrecognized or unsupported audio container".to_owned(),
        });
    }

    guessed.read().map_err(|err| CoreError::MetadataBackend {
        path: original_path.to_path_buf(),
        message: format!("failed to parse staged audio file: {err}"),
    })
}

fn map_file_type(file_type: FileType, path: &Path) -> AudioFormat {
    match file_type {
        FileType::Mpeg => {
            let is_mp2 = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("mp2"));
            if is_mp2 {
                AudioFormat::Mp2
            } else {
                AudioFormat::Mp3
            }
        }
        FileType::Flac => AudioFormat::Flac,
        FileType::Vorbis => AudioFormat::OggVorbis,
        FileType::Opus => AudioFormat::Opus,
        FileType::Speex => AudioFormat::Speex,
        FileType::Mp4 => AudioFormat::Mp4,
        FileType::Aac => AudioFormat::Aac,
        FileType::Wav => AudioFormat::Wav,
        FileType::Aiff => AudioFormat::Aiff,
        FileType::WavPack => AudioFormat::WavPack,
        FileType::Mpc => AudioFormat::Musepack,
        FileType::Ape => AudioFormat::MonkeysAudio,
        _ => AudioFormat::Unknown,
    }
}

const fn map_tag_type(tag_type: TagType) -> TagFormat {
    match tag_type {
        TagType::Id3v1 => TagFormat::Id3v1,
        TagType::Id3v2 => TagFormat::Id3v24,
        TagType::VorbisComments => TagFormat::VorbisComments,
        TagType::Ape => TagFormat::ApeV2,
        TagType::Mp4Ilst => TagFormat::Mp4Ilst,
        TagType::RiffInfo => TagFormat::RiffInfo,
        TagType::AiffText => TagFormat::AiffText,
        _ => TagFormat::Unknown,
    }
}

fn extract_properties(tagged: &TaggedFile, format: AudioFormat) -> AudioProperties {
    let props = tagged.properties();
    let duration_ms = u64::try_from(props.duration().as_millis()).unwrap_or(u64::MAX);
    AudioProperties {
        duration_ms,
        bitrate_kbps: props.audio_bitrate().or_else(|| props.overall_bitrate()),
        sample_rate_hz: props.sample_rate(),
        bit_depth: props.bit_depth(),
        channels: props.channels(),
        is_vbr: None,
        codec: Some(format.display_name().to_owned()),
    }
}

fn extract_metadata(tag: &Tag) -> TrackMetadata {
    let mut meta = TrackMetadata {
        title: first_non_empty(tag, ItemKey::TrackTitle),
        artists: collect_strings(tag, ItemKey::TrackArtist, Some(ItemKey::TrackArtists)),
        album: first_non_empty(tag, ItemKey::AlbumTitle),
        album_artists: collect_strings(tag, ItemKey::AlbumArtist, Some(ItemKey::AlbumArtists)),
        track: extract_track_number(tag),
        disc: extract_disc_number(tag),
        genres: collect_strings(tag, ItemKey::Genre, None),
        release_date: extract_release_date(tag),
        composers: collect_strings(tag, ItemKey::Composer, None),
        original_artist: first_non_empty(tag, ItemKey::OriginalArtist),
        copyright: first_non_empty(tag, ItemKey::CopyrightMessage),
        publisher: first_non_empty(tag, ItemKey::Publisher)
            .or_else(|| first_non_empty(tag, ItemKey::Label)),
        url: first_text_or_locator(tag, ItemKey::AudioFileUrl)
            .or_else(|| first_text_or_locator(tag, ItemKey::TrackArtistUrl))
            .or_else(|| first_text_or_locator(tag, ItemKey::PublisherUrl)),
        encoded_by: first_non_empty(tag, ItemKey::EncodedBy)
            .or_else(|| first_non_empty(tag, ItemKey::EncoderSoftware)),
        comment: first_non_empty(tag, ItemKey::Comment)
            .or_else(|| first_non_empty(tag, ItemKey::Description)),
        lyrics: first_non_empty(tag, ItemKey::UnsyncLyrics)
            .or_else(|| first_non_empty(tag, ItemKey::Lyrics)),
        bpm: extract_bpm(tag),
        isrc: first_non_empty(tag, ItemKey::Isrc),
        musicbrainz: MusicBrainzIds {
            recording_id: first_non_empty(tag, ItemKey::MusicBrainzRecordingId),
            track_id: first_non_empty(tag, ItemKey::MusicBrainzTrackId),
            album_id: first_non_empty(tag, ItemKey::MusicBrainzReleaseId),
            artist_id: first_non_empty(tag, ItemKey::MusicBrainzArtistId),
            album_artist_id: first_non_empty(tag, ItemKey::MusicBrainzReleaseArtistId),
            release_group_id: first_non_empty(tag, ItemKey::MusicBrainzReleaseGroupId),
        },
        custom_fields: Vec::new(),
        artworks: extract_artworks(tag),
    };

    for item in tag.items() {
        if is_standard_mapped_key(item.key()) {
            continue;
        }
        let value = match item.value() {
            ItemValue::Text(s) | ItemValue::Locator(s) if !s.is_empty() => s.clone(),
            _ => continue,
        };
        let key_name = item
            .key()
            .map_key(tag.tag_type())
            .map_or_else(|| format!("{:?}", item.key()), str::to_owned);
        meta.custom_fields.push(CustomField {
            key: key_name,
            value,
        });
    }

    if tag.tag_type() == TagType::Ape {
        enrich_from_ape_tag(tag, &mut meta);
    }

    meta
}

/// Extracts APEv2-specific binary cover art items (stored in `lofty`'s companion `ApeTag`
/// rather than generic `Tag::pictures()`) and optional `"BPM"` text items.
fn enrich_from_ape_tag(tag: &Tag, meta: &mut TrackMetadata) {
    let ape_tag: ApeTag = tag.clone().into();
    for item in &ape_tag {
        let key = item.key();
        if meta.bpm.is_none()
            && key.eq_ignore_ascii_case("BPM")
            && let Some(raw) = item.value().text()
            && let Ok(parsed) = raw.trim().parse::<u16>()
        {
            meta.bpm = Some(parsed);
        }

        if key.to_ascii_lowercase().starts_with("cover art")
            && let ItemValue::Binary(bytes) = item.value()
            && let Ok(pic) = Picture::from_ape_bytes(key, bytes)
        {
            let data = pic.data().to_vec();
            let (width, height) =
                inspect_dimensions(&data).map_or((None, None), |(w, h)| (Some(w), Some(h)));
            let mime_type = pic.mime_type().map_or_else(
                || {
                    musictag_core::ImageFormat::from_magic_bytes(&data)
                        .mime_type()
                        .to_owned()
                },
                |m| m.as_str().to_owned(),
            );
            meta.artworks.push(Artwork {
                artwork_type: map_lofty_picture_type(pic.pic_type()),
                mime_type,
                description: pic.description().unwrap_or_default().to_owned(),
                data,
                width,
                height,
            });
        }
    }
}

fn apply_metadata_to_tag(tag: &mut Tag, meta: &TrackMetadata, caps: &FormatCapabilities) {
    apply_core_fields(tag, meta);
    apply_extended_and_custom_fields(tag, meta);
    if caps.supports_artwork {
        apply_artworks(tag, &meta.artworks);
    }
}

fn apply_core_fields(tag: &mut Tag, meta: &TrackMetadata) {
    set_single_text(tag, ItemKey::TrackTitle, meta.title.as_deref());
    set_multi_text(tag, ItemKey::TrackArtist, &meta.artists);
    tag.remove_key(ItemKey::TrackArtists);

    set_single_text(tag, ItemKey::AlbumTitle, meta.album.as_deref());
    set_multi_text(tag, ItemKey::AlbumArtist, &meta.album_artists);
    tag.remove_key(ItemKey::AlbumArtists);

    set_single_text(
        tag,
        ItemKey::TrackNumber,
        meta.track.number.map(|n| n.to_string()).as_deref(),
    );
    set_single_text(
        tag,
        ItemKey::TrackTotal,
        meta.track.total.map(|n| n.to_string()).as_deref(),
    );

    set_single_text(
        tag,
        ItemKey::DiscNumber,
        meta.disc.number.map(|n| n.to_string()).as_deref(),
    );
    set_single_text(
        tag,
        ItemKey::DiscTotal,
        meta.disc.total.map(|n| n.to_string()).as_deref(),
    );

    set_multi_text(tag, ItemKey::Genre, &meta.genres);

    tag.remove_key(ItemKey::RecordingDate);
    tag.remove_key(ItemKey::Year);
    tag.remove_key(ItemKey::ReleaseDate);
    if let Some(date) = meta.release_date {
        let formatted = date.to_string();
        if !tag.insert_text(ItemKey::RecordingDate, formatted) {
            let _ = tag.insert_text(ItemKey::Year, date.year.to_string());
        }
    }

    set_multi_text(tag, ItemKey::Composer, &meta.composers);
    set_single_text(
        tag,
        ItemKey::OriginalArtist,
        meta.original_artist.as_deref(),
    );
    set_single_text(tag, ItemKey::CopyrightMessage, meta.copyright.as_deref());
}

fn apply_extended_and_custom_fields(tag: &mut Tag, meta: &TrackMetadata) {
    tag.remove_key(ItemKey::Publisher);
    tag.remove_key(ItemKey::Label);
    if let Some(publisher) = meta.publisher.as_deref().filter(|s| !s.is_empty())
        && !tag.insert_text(ItemKey::Publisher, publisher.to_owned())
    {
        let _ = tag.insert_text(ItemKey::Label, publisher.to_owned());
    }

    tag.remove_key(ItemKey::AudioFileUrl);
    if let Some(url) = meta.url.as_deref().filter(|s| !s.is_empty()) {
        let inserted_locator = tag.insert(TagItem::new(
            ItemKey::AudioFileUrl,
            ItemValue::Locator(url.to_owned()),
        ));
        if !inserted_locator {
            let _ = tag.insert_text(ItemKey::AudioFileUrl, url.to_owned());
        }
    }

    tag.remove_key(ItemKey::EncodedBy);
    if let Some(encoded) = meta.encoded_by.as_deref().filter(|s| !s.is_empty())
        && !tag.insert_text(ItemKey::EncodedBy, encoded.to_owned())
    {
        let _ = tag.insert_text(ItemKey::EncoderSoftware, encoded.to_owned());
    }

    tag.remove_key(ItemKey::Comment);
    if let Some(comment) = meta.comment.as_deref().filter(|s| !s.is_empty())
        && !tag.insert_text(ItemKey::Comment, comment.to_owned())
    {
        let _ = tag.insert_text(ItemKey::Description, comment.to_owned());
    }

    tag.remove_key(ItemKey::UnsyncLyrics);
    tag.remove_key(ItemKey::Lyrics);
    if let Some(lyrics) = meta.lyrics.as_deref().filter(|s| !s.is_empty())
        && !tag.insert_text(ItemKey::UnsyncLyrics, lyrics.to_owned())
    {
        let _ = tag.insert_text(ItemKey::Lyrics, lyrics.to_owned());
    }

    tag.remove_key(ItemKey::IntegerBpm);
    tag.remove_key(ItemKey::Bpm);
    if let Some(bpm) = meta.bpm {
        let bpm_str = bpm.to_string();
        if !tag.insert_text(ItemKey::IntegerBpm, bpm_str.clone()) {
            let _ = tag.insert_text(ItemKey::Bpm, bpm_str);
        }
    }

    set_single_text(tag, ItemKey::Isrc, meta.isrc.as_deref());
    set_single_text(
        tag,
        ItemKey::MusicBrainzRecordingId,
        meta.musicbrainz.recording_id.as_deref(),
    );
    set_single_text(
        tag,
        ItemKey::MusicBrainzTrackId,
        meta.musicbrainz.track_id.as_deref(),
    );
    set_single_text(
        tag,
        ItemKey::MusicBrainzReleaseId,
        meta.musicbrainz.album_id.as_deref(),
    );
    set_single_text(
        tag,
        ItemKey::MusicBrainzArtistId,
        meta.musicbrainz.artist_id.as_deref(),
    );
    set_single_text(
        tag,
        ItemKey::MusicBrainzReleaseArtistId,
        meta.musicbrainz.album_artist_id.as_deref(),
    );
    set_single_text(
        tag,
        ItemKey::MusicBrainzReleaseGroupId,
        meta.musicbrainz.release_group_id.as_deref(),
    );

    // Apply user-edited custom fields mapped to recognized non-standard keys for this tag type.
    for custom in &meta.custom_fields {
        if custom.value.is_empty() {
            continue;
        }
        if let Some(item_key) = ItemKey::from_key(tag.tag_type(), &custom.key)
            && !is_standard_mapped_key(item_key)
        {
            let _ = tag.insert_text(item_key, custom.value.clone());
        }
    }
}

fn apply_artworks(tag: &mut Tag, artworks: &[Artwork]) {
    while tag.picture_count() > 0 {
        let _ = tag.remove_picture(0);
    }
    for art in artworks {
        if art.data.is_empty() {
            continue;
        }
        let mime = if art.mime_type.is_empty() {
            MimeType::from_str(art.detected_format().mime_type())
        } else {
            MimeType::from_str(&art.mime_type)
        };
        let mut builder = Picture::unchecked(art.data.clone())
            .pic_type(map_artwork_type_to_lofty(art.artwork_type))
            .mime_type(mime);
        if !art.description.is_empty() {
            builder = builder.description(art.description.clone());
        }
        tag.push_picture(builder.build());
    }
}

fn apply_id3v1_metadata(tag: &mut Tag, meta: &TrackMetadata) {
    set_single_text(tag, ItemKey::TrackTitle, meta.title.as_deref());
    set_single_text(
        tag,
        ItemKey::TrackArtist,
        meta.artists.first().map(String::as_str),
    );
    set_single_text(tag, ItemKey::AlbumTitle, meta.album.as_deref());
    set_single_text(
        tag,
        ItemKey::Year,
        meta.release_date.map(|d| d.year.to_string()).as_deref(),
    );
    set_single_text(
        tag,
        ItemKey::TrackNumber,
        meta.track.number.map(|n| n.to_string()).as_deref(),
    );
    set_single_text(tag, ItemKey::Genre, meta.genres.first().map(String::as_str));
    set_single_text(tag, ItemKey::Comment, meta.comment.as_deref());
}

fn set_single_text(tag: &mut Tag, key: ItemKey, value: Option<&str>) {
    tag.remove_key(key);
    if let Some(text) = value.filter(|s| !s.is_empty()) {
        let _ = tag.insert_text(key, text.to_owned());
    }
}

fn set_multi_text(tag: &mut Tag, key: ItemKey, values: &[String]) {
    tag.remove_key(key);
    let non_empty: Vec<&str> = values
        .iter()
        .map(String::as_str)
        .filter(|s| !s.is_empty())
        .collect();
    if non_empty.is_empty() {
        return;
    }

    // APEv2, RIFF INFO, AIFF Text, and ID3v1 enforce unique keys per tag;
    // join multiple values so no artists/genres are silently overwritten by the last entry.
    let supports_repeated_keys = matches!(
        tag.tag_type(),
        TagType::VorbisComments | TagType::Id3v2 | TagType::Mp4Ilst
    );
    if !supports_repeated_keys && non_empty.len() > 1 {
        let _ = tag.insert_text(key, non_empty.join("; "));
        return;
    }

    if let Some((first, rest)) = non_empty.split_first() {
        let _ = tag.insert_text(key, (*first).to_owned());
        for extra in rest {
            let _ = tag.push(TagItem::new(key, ItemValue::Text((*extra).to_owned())));
        }
    }
}

fn first_non_empty(tag: &Tag, key: ItemKey) -> Option<String> {
    tag.get_string(key)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn first_text_or_locator(tag: &Tag, key: ItemKey) -> Option<String> {
    tag.get_items(key).find_map(|item| match item.value() {
        ItemValue::Text(s) | ItemValue::Locator(s) if !s.trim().is_empty() => {
            Some(s.trim().to_owned())
        }
        _ => None,
    })
}

fn collect_strings(tag: &Tag, primary: ItemKey, fallback: Option<ItemKey>) -> Vec<String> {
    let mut values: Vec<String> = tag
        .get_strings(primary)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();

    if values.is_empty()
        && let Some(fb) = fallback
    {
        values = tag
            .get_strings(fb)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
    }
    values
}

fn extract_track_number(tag: &Tag) -> TrackNumber {
    let mut track = tag
        .get_string(ItemKey::TrackNumber)
        .and_then(|raw| TrackNumber::parse_pair(raw).ok())
        .unwrap_or_default();

    if track.total.is_none()
        && let Some(total) = tag
            .get_string(ItemKey::TrackTotal)
            .and_then(|s| s.trim().parse::<u32>().ok())
    {
        track.total = Some(total);
    }
    track
}

fn extract_disc_number(tag: &Tag) -> DiscNumber {
    let mut disc = tag
        .get_string(ItemKey::DiscNumber)
        .and_then(|raw| DiscNumber::parse_pair(raw).ok())
        .unwrap_or_default();

    if disc.total.is_none()
        && let Some(total) = tag
            .get_string(ItemKey::DiscTotal)
            .and_then(|s| s.trim().parse::<u32>().ok())
    {
        disc.total = Some(total);
    }
    disc
}

fn extract_release_date(tag: &Tag) -> Option<ReleaseDate> {
    for key in [ItemKey::RecordingDate, ItemKey::Year, ItemKey::ReleaseDate] {
        if let Some(raw) = tag.get_string(key)
            && let Ok(parsed) = ReleaseDate::parse(raw)
        {
            return Some(parsed);
        }
    }
    None
}

fn extract_bpm(tag: &Tag) -> Option<u16> {
    for key in [ItemKey::IntegerBpm, ItemKey::Bpm] {
        if let Some(raw) = tag.get_string(key) {
            let trimmed = raw.trim();
            if let Ok(int_bpm) = trimmed.parse::<u16>() {
                return Some(int_bpm);
            }
            if let Ok(float_bpm) = trimmed.parse::<f64>()
                && float_bpm.is_finite()
                && float_bpm >= 0.0
                && float_bpm <= f64::from(u16::MAX)
            {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                return Some(float_bpm.round() as u16);
            }
        }
    }
    None
}

fn extract_artworks(tag: &Tag) -> Vec<Artwork> {
    tag.pictures()
        .iter()
        .map(|pic| {
            let data = pic.data().to_vec();
            let (width, height) =
                inspect_dimensions(&data).map_or((None, None), |(w, h)| (Some(w), Some(h)));
            let mime_type = pic.mime_type().map_or_else(
                || {
                    musictag_core::ImageFormat::from_magic_bytes(&data)
                        .mime_type()
                        .to_owned()
                },
                |m| m.as_str().to_owned(),
            );
            Artwork {
                artwork_type: map_lofty_picture_type(pic.pic_type()),
                mime_type,
                description: pic.description().unwrap_or_default().to_owned(),
                data,
                width,
                height,
            }
        })
        .collect()
}

const fn map_lofty_picture_type(pic_type: PictureType) -> ArtworkType {
    match pic_type {
        PictureType::Icon => ArtworkType::FileIcon,
        PictureType::OtherIcon => ArtworkType::OtherFileIcon,
        PictureType::CoverFront => ArtworkType::FrontCover,
        PictureType::CoverBack => ArtworkType::BackCover,
        PictureType::Leaflet => ArtworkType::LeafletPage,
        PictureType::Media => ArtworkType::Media,
        PictureType::LeadArtist => ArtworkType::LeadArtist,
        PictureType::Artist => ArtworkType::Artist,
        PictureType::Conductor => ArtworkType::Conductor,
        PictureType::Band => ArtworkType::Band,
        PictureType::Composer => ArtworkType::Composer,
        PictureType::Lyricist => ArtworkType::Lyricist,
        PictureType::RecordingLocation => ArtworkType::RecordingLocation,
        PictureType::DuringRecording => ArtworkType::DuringRecording,
        PictureType::DuringPerformance => ArtworkType::DuringPerformance,
        PictureType::ScreenCapture => ArtworkType::ScreenCapture,
        PictureType::BrightFish => ArtworkType::BrightColouredFish,
        PictureType::Illustration => ArtworkType::Illustration,
        PictureType::BandLogo => ArtworkType::BandLogo,
        PictureType::PublisherLogo => ArtworkType::PublisherLogo,
        _ => ArtworkType::Other,
    }
}

const fn map_artwork_type_to_lofty(artwork_type: ArtworkType) -> PictureType {
    match artwork_type {
        ArtworkType::Other => PictureType::Other,
        ArtworkType::FileIcon => PictureType::Icon,
        ArtworkType::OtherFileIcon => PictureType::OtherIcon,
        ArtworkType::FrontCover => PictureType::CoverFront,
        ArtworkType::BackCover => PictureType::CoverBack,
        ArtworkType::LeafletPage => PictureType::Leaflet,
        ArtworkType::Media => PictureType::Media,
        ArtworkType::LeadArtist => PictureType::LeadArtist,
        ArtworkType::Artist => PictureType::Artist,
        ArtworkType::Conductor => PictureType::Conductor,
        ArtworkType::Band => PictureType::Band,
        ArtworkType::Composer => PictureType::Composer,
        ArtworkType::Lyricist => PictureType::Lyricist,
        ArtworkType::RecordingLocation => PictureType::RecordingLocation,
        ArtworkType::DuringRecording => PictureType::DuringRecording,
        ArtworkType::DuringPerformance => PictureType::DuringPerformance,
        ArtworkType::ScreenCapture => PictureType::ScreenCapture,
        ArtworkType::BrightColouredFish => PictureType::BrightFish,
        ArtworkType::Illustration => PictureType::Illustration,
        ArtworkType::BandLogo => PictureType::BandLogo,
        ArtworkType::PublisherLogo => PictureType::PublisherLogo,
    }
}

const fn is_standard_mapped_key(key: ItemKey) -> bool {
    matches!(
        key,
        ItemKey::TrackTitle
            | ItemKey::TrackArtist
            | ItemKey::TrackArtists
            | ItemKey::AlbumTitle
            | ItemKey::AlbumArtist
            | ItemKey::AlbumArtists
            | ItemKey::TrackNumber
            | ItemKey::TrackTotal
            | ItemKey::DiscNumber
            | ItemKey::DiscTotal
            | ItemKey::Genre
            | ItemKey::RecordingDate
            | ItemKey::Year
            | ItemKey::ReleaseDate
            | ItemKey::Composer
            | ItemKey::OriginalArtist
            | ItemKey::CopyrightMessage
            | ItemKey::Publisher
            | ItemKey::Label
            | ItemKey::AudioFileUrl
            | ItemKey::TrackArtistUrl
            | ItemKey::PublisherUrl
            | ItemKey::EncodedBy
            | ItemKey::EncoderSoftware
            | ItemKey::Comment
            | ItemKey::Description
            | ItemKey::UnsyncLyrics
            | ItemKey::Lyrics
            | ItemKey::IntegerBpm
            | ItemKey::Bpm
            | ItemKey::Isrc
            | ItemKey::MusicBrainzRecordingId
            | ItemKey::MusicBrainzTrackId
            | ItemKey::MusicBrainzReleaseId
            | ItemKey::MusicBrainzArtistId
            | ItemKey::MusicBrainzReleaseArtistId
            | ItemKey::MusicBrainzReleaseGroupId
    )
}
