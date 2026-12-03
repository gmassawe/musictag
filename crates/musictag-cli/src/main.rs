//! Command-line interface for **MusicTag**, sharing the GUI-independent `musictag-app` layer.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand, ValueEnum};
use musictag_app::filesystem::{CancellationFlag, LocalFileSystem, PatternTemplate, RenderOptions};
use musictag_app::metadata::{LoftyMetadataEngine, format_capabilities};
use musictag_app::{
    AppConfig, BatchFieldPatch, ConfigStore, FieldUpdate, MusicTagApp, export_metadata_csv,
    export_metadata_json, import_metadata_csv, import_metadata_json,
};
use musictag_core::{
    AudioFormat, CompilationTitleSplit, FileId, ReleaseDate, TagCleanupOptions, WhitespaceMode,
    validate_metadata,
};
use musictag_providers::{
    MusicBrainzClient, ReleaseSearchQuery, ShazamClient, apply_shazam_to_metadata,
};
use tracing_subscriber::EnvFilter;

#[derive(Debug, Parser)]
#[command(
    name = "musictag",
    version,
    about = "Modern Rust audio metadata editor CLI (shares musictag-app core)"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Inspect audio metadata, stream properties, and validation warnings.
    Inspect {
        /// Audio file or directory path.
        path: PathBuf,
        /// Scan subdirectories recursively.
        #[arg(short, long, default_value_t = true)]
        recursive: bool,
        /// Output structured JSON instead of plain text.
        #[arg(long)]
        json: bool,
    },
    /// Edit metadata fields across a file or directory.
    Tag {
        /// Audio file or directory path.
        path: PathBuf,
        /// Set track title.
        #[arg(long)]
        title: Option<String>,
        /// Set track artist(s), semicolon-separated.
        #[arg(long)]
        artist: Option<String>,
        /// Set album title.
        #[arg(long)]
        album: Option<String>,
        /// Set genre(s), semicolon-separated.
        #[arg(long)]
        genre: Option<String>,
        /// Set release date (`YYYY`, `YYYY-MM`, or `YYYY-MM-DD`).
        #[arg(long)]
        date: Option<String>,
        /// Auto-number tracks sequentially (`1..N`) per directory.
        #[arg(long)]
        auto_number: bool,
        /// Preview changes without writing to disk.
        #[arg(long)]
        dry_run: bool,
    },
    /// Fill tags from filenames/paths using a pattern mask (e.g. `%a/%b/%n - %t`).
    Fill {
        /// Target directory or file.
        path: PathBuf,
        /// Pattern template (`%a`/`{artist}`, `%b`/`{album}`, `%n`/`{track}`, `%t`/`{title}`).
        #[arg(short, long)]
        pattern: String,
        /// Overwrite non-empty existing tags.
        #[arg(long)]
        overwrite: bool,
        /// Preview extracted tags without writing to disk.
        #[arg(long)]
        dry_run: bool,
    },
    /// Rename audio files from tags using a template (e.g. `{track} - {title}`).
    Rename {
        /// Target directory or file.
        path: PathBuf,
        /// Destination template.
        #[arg(short, long)]
        pattern: String,
        /// Preview proposed renames & conflict checks without modifying disk.
        #[arg(long)]
        dry_run: bool,
    },
    /// Export metadata from a directory or file to JSON or CSV.
    Export {
        /// Source directory or file.
        path: PathBuf,
        /// Output format (`json` or `csv`).
        #[arg(short, long, value_enum, default_value_t = ExportFormat::Json)]
        format: ExportFormat,
        /// Destination file path (prints to stdout if omitted).
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Import metadata from a JSON or CSV file onto matching audio files.
    Import {
        /// Target audio directory.
        path: PathBuf,
        /// Input JSON or CSV file path.
        #[arg(short, long)]
        input: PathBuf,
        /// Preview imported changes without writing to disk.
        #[arg(long)]
        dry_run: bool,
    },
    /// Display MusicTag's verified audio format read/write capability matrix.
    Formats,
    /// Optional online lookup against MusicBrainz WS/2 (requires network).
    Lookup {
        /// Artist name.
        #[arg(long)]
        artist: Option<String>,
        /// Album / release title.
        #[arg(long)]
        release: Option<String>,
        /// Maximum candidates to return (1..=25).
        #[arg(long, default_value_t = 5)]
        limit: u8,
    },
    /// Optional audio recognition using Shazam (`shazam-api.com`, requires API key).
    Shazam {
        /// Audio file or directory to recognize.
        path: PathBuf,
        /// Shazam API key (falls back to `SHAZAM_API_KEY` env var or saved MusicTag settings).
        #[arg(long)]
        api_key: Option<String>,
        /// Override Shazam recognition API endpoint URL.
        #[arg(long)]
        endpoint: Option<String>,
        /// Apply matched tags (and artwork) directly to the audio file(s) on disk.
        #[arg(long)]
        apply: bool,
        /// Overwrite existing non-empty tags when `--apply` is enabled.
        #[arg(long)]
        overwrite: bool,
        /// Only recognize files that are missing Title, Artist, or Album tags (auto-discover mode).
        #[arg(long)]
        missing_only: bool,
        /// Skip downloading cover art from Shazam matches.
        #[arg(long)]
        no_artwork: bool,
    },
    /// Bulk clean up website/handle spam, release-group copyright junk, and messy artist names.
    Clean {
        /// Audio file or directory to clean.
        path: PathBuf,
        /// Clear all Comment fields completely.
        #[arg(long)]
        clear_comments: bool,
        /// Clear all Copyright fields completely.
        #[arg(long)]
        clear_copyright: bool,
        /// Clear all Lyrics fields completely.
        #[arg(long)]
        clear_lyrics: bool,
        /// Split compilation titles when Artist is blank or "Various" (`off`, `title-artist`, `artist-title`).
        #[arg(long, value_enum, default_value_t = CliCompilationSplit::TitleArtist)]
        compilation_split: CliCompilationSplit,
        /// Preview how many files would be cleaned without writing to disk.
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliCompilationSplit {
    Off,
    TitleArtist,
    ArtistTitle,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ExportFormat {
    Json,
    Csv,
}

type App = MusicTagApp<LoftyMetadataEngine, LoftyMetadataEngine, LocalFileSystem>;

fn main() -> Result<()> {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn"));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();

    let cli = Cli::parse();
    match cli.command {
        Commands::Inspect {
            path,
            recursive,
            json,
        } => cmd_inspect(&path, recursive, json),
        Commands::Tag {
            path,
            title,
            artist,
            album,
            genre,
            date,
            auto_number,
            dry_run,
        } => cmd_tag(
            &path,
            title,
            artist,
            album,
            genre,
            date,
            auto_number,
            dry_run,
        ),
        Commands::Fill {
            path,
            pattern,
            overwrite,
            dry_run,
        } => cmd_fill(&path, &pattern, overwrite, dry_run),
        Commands::Rename {
            path,
            pattern,
            dry_run,
        } => cmd_rename(&path, &pattern, dry_run),
        Commands::Export {
            path,
            format,
            output,
        } => cmd_export(&path, format, output.as_deref()),
        Commands::Import {
            path,
            input,
            dry_run,
        } => cmd_import(&path, &input, dry_run),
        Commands::Formats => {
            cmd_formats();
            Ok(())
        }
        Commands::Lookup {
            artist,
            release,
            limit,
        } => cmd_lookup(artist, release, limit),
        Commands::Shazam {
            path,
            api_key,
            endpoint,
            apply,
            overwrite,
            missing_only,
            no_artwork,
        } => cmd_shazam(
            &path,
            ShazamCliOpts {
                api_key,
                endpoint,
                apply,
                overwrite,
                missing_only,
                fetch_artwork: !no_artwork,
            },
        ),
        Commands::Clean {
            path,
            clear_comments,
            clear_copyright,
            clear_lyrics,
            compilation_split,
            dry_run,
        } => cmd_clean(
            &path,
            &TagCleanupOptions {
                clear_comment: clear_comments,
                clear_copyright,
                clear_lyrics,
                compilation_split: match compilation_split {
                    CliCompilationSplit::Off => CompilationTitleSplit::Off,
                    CliCompilationSplit::TitleArtist => CompilationTitleSplit::TitleDashArtist,
                    CliCompilationSplit::ArtistTitle => CompilationTitleSplit::ArtistDashTitle,
                },
                ..TagCleanupOptions::default()
            },
            dry_run,
        ),
    }
}

fn load_app(path: &Path, recursive: bool) -> Result<(App, Vec<FileId>)> {
    let engine = LoftyMetadataEngine::new();
    let config = AppConfig {
        scan_recursive: recursive,
        ..AppConfig::default()
    };
    let mut app = MusicTagApp::new(engine, engine, LocalFileSystem::new(), config);

    if path.is_file() {
        let reader = LoftyMetadataEngine::new();
        let file = musictag_core::MetadataReader::read_file(&reader, FileId(1), path)
            .with_context(|| format!("failed to read audio file '{}'", path.display()))?;
        let root = path
            .parent()
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        app.replace_library_files(root, vec![file]);
    } else {
        let cancel = CancellationFlag::new();
        let scan = app
            .open_directory(path, &cancel, |_| {})
            .with_context(|| format!("failed to scan '{}'", path.display()))?;
        for err in &scan.errors {
            tracing::warn!(path = %err.path.display(), error = %err.message, "skipped file");
        }
    }

    let ids: Vec<FileId> = app.library().all_files().iter().map(|f| f.id).collect();
    Ok((app, ids))
}

fn cmd_inspect(path: &Path, recursive: bool, json: bool) -> Result<()> {
    let (app, _) = load_app(path, recursive)?;
    let files = app.library().all_files();
    if json {
        println!("{}", export_metadata_json(files)?);
        return Ok(());
    }

    for file in files {
        let m = &file.metadata;
        let issues = validate_metadata(m, None);
        println!(
            "{} | {} | {} | #{} {} — {} ({}) [{} art, {} warning(s)]",
            file.path.display(),
            file.format,
            file.properties.formatted_duration(),
            m.track
                .number
                .map_or_else(|| "-".to_owned(), |n| n.to_string()),
            m.title.as_deref().unwrap_or("<untitled>"),
            m.artist_display(),
            m.album.as_deref().unwrap_or("<no album>"),
            m.artworks.len(),
            issues.len()
        );
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn cmd_tag(
    path: &Path,
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    genre: Option<String>,
    date: Option<String>,
    auto_number: bool,
    dry_run: bool,
) -> Result<()> {
    let (mut app, ids) = load_app(path, true)?;
    let mut field_patch = BatchFieldPatch::default();
    if let Some(t) = title {
        field_patch.title = FieldUpdate::Set(t);
    }
    if let Some(a) = artist {
        field_patch.artists = FieldUpdate::Set(split_semi(&a));
    }
    if let Some(al) = album {
        field_patch.album = FieldUpdate::Set(al);
    }
    if let Some(g) = genre {
        field_patch.genres = FieldUpdate::Set(split_semi(&g));
    }
    if let Some(d) = date {
        let parsed = ReleaseDate::parse(&d)?;
        field_patch.release_date = FieldUpdate::Set(parsed);
    }

    let patched = app.apply_batch_patch(&ids, &field_patch, "CLI tag edit");
    let numbered = if auto_number {
        app.auto_number_tracks(&ids, 1, true, true)
    } else {
        0
    };

    if dry_run {
        println!(
            "[dry-run] Would update {} file(s) ({} numbered)",
            app.library().dirty_count(),
            numbered
        );
        return Ok(());
    }

    let report = app.commit_files(&ids, None);
    println!(
        "Patched {patched}, numbered {numbered}, saved {} tag(s), {} failure(s)",
        report.saved_tags,
        report.total_failures()
    );
    if report.total_failures() > 0 {
        bail!("{} tag write failure(s) occurred", report.total_failures());
    }
    Ok(())
}

fn cmd_fill(path: &Path, pattern: &str, overwrite: bool, dry_run: bool) -> Result<()> {
    let (mut app, ids) = load_app(path, true)?;
    let template = PatternTemplate::parse(pattern)?;
    let diffs = app.preview_tags_from_filenames(
        &ids,
        &template,
        overwrite,
        WhitespaceMode::UnderscoresToSpaces,
    )?;

    if dry_run {
        for diff in &diffs {
            println!(
                "[dry-run] {} -> changed: {}",
                diff.current_path.display(),
                diff.changed_fields.join(", ")
            );
        }
        return Ok(());
    }

    let filled = app.apply_tags_from_filenames(
        &ids,
        &template,
        overwrite,
        WhitespaceMode::UnderscoresToSpaces,
    )?;
    let report = app.commit_files(&ids, None);
    println!(
        "Filled {filled} file(s), saved {} tag(s), {} failure(s)",
        report.saved_tags,
        report.total_failures()
    );
    if report.total_failures() > 0 {
        bail!("{} tag write failure(s) occurred", report.total_failures());
    }
    Ok(())
}

fn cmd_rename(path: &Path, pattern: &str, dry_run: bool) -> Result<()> {
    let (mut app, ids) = load_app(path, true)?;
    let template = PatternTemplate::parse(pattern)?;
    let preview = app.stage_rename_from_tags(&ids, &template, &RenderOptions::default())?;

    for conflict in &preview.conflicts {
        eprintln!(
            "Conflict: {} ({})",
            conflict.destination.display(),
            conflict.reason
        );
    }

    if dry_run {
        for op in &preview.operations {
            println!("[dry-run] {} -> {}", op.from.display(), op.to.display());
        }
        return Ok(());
    }

    let report = app.commit_files(&ids, None);
    println!(
        "Renamed {} file(s), skipped {}, {} failure(s)",
        report.rename_report.succeeded, report.rename_report.skipped, report.rename_report.failed
    );
    if report.total_failures() > 0 {
        bail!("{} rename failure(s) occurred", report.total_failures());
    }
    Ok(())
}

fn cmd_export(path: &Path, format: ExportFormat, output: Option<&Path>) -> Result<()> {
    let (app, _) = load_app(path, true)?;
    let files = app.library().all_files();
    let payload = match format {
        ExportFormat::Json => export_metadata_json(files)?,
        ExportFormat::Csv => export_metadata_csv(files)?,
    };

    if let Some(dest) = output {
        fs::write(dest, payload)
            .with_context(|| format!("failed to write export file '{}'", dest.display()))?;
        println!("Exported {} file(s) to {}", files.len(), dest.display());
    } else {
        println!("{payload}");
    }
    Ok(())
}

fn cmd_import(path: &Path, input: &Path, dry_run: bool) -> Result<()> {
    let (mut app, ids) = load_app(path, true)?;
    let raw = fs::read_to_string(input)
        .with_context(|| format!("failed to read import file '{}'", input.display()))?;

    let is_csv = input
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("csv"));

    let records = if is_csv {
        import_metadata_csv(&raw)?
    } else {
        import_metadata_json(&raw)?
    };

    let matched = app.apply_imported_records(&records);
    if dry_run {
        println!("[dry-run] Would apply imported metadata to {matched} file(s)");
        return Ok(());
    }

    let report = app.commit_files(&ids, None);
    println!(
        "Imported {matched} file(s), saved {} tag(s), {} failure(s)",
        report.saved_tags,
        report.total_failures()
    );
    if report.total_failures() > 0 {
        bail!(
            "{} import save failure(s) occurred",
            report.total_failures()
        );
    }
    Ok(())
}

fn cmd_formats() {
    let all = [
        AudioFormat::Mp3,
        AudioFormat::Mp2,
        AudioFormat::Flac,
        AudioFormat::OggVorbis,
        AudioFormat::Opus,
        AudioFormat::Speex,
        AudioFormat::Mp4,
        AudioFormat::Aac,
        AudioFormat::Wav,
        AudioFormat::Aiff,
        AudioFormat::WavPack,
        AudioFormat::Musepack,
        AudioFormat::MonkeysAudio,
        AudioFormat::Wma,
        AudioFormat::Dsf,
    ];
    println!(
        "{:<16} {:<6} {:<6} {:<8} EXTENSIONS",
        "FORMAT", "READ", "WRITE", "ARTWORK"
    );
    for fmt in all {
        let caps = format_capabilities(fmt);
        println!(
            "{:<16} {:<6} {:<6} {:<8} {}",
            fmt.display_name(),
            if caps.can_read { "yes" } else { "no" },
            if caps.can_write { "yes" } else { "no" },
            if caps.supports_artwork { "yes" } else { "no" },
            fmt.common_extensions().join(", ")
        );
    }
}

fn cmd_lookup(artist: Option<String>, release: Option<String>, limit: u8) -> Result<()> {
    let client = MusicBrainzClient::new("https://musictag.dev")?;
    let candidates = client.search_releases(&ReleaseSearchQuery {
        artist,
        release,
        limit,
    })?;
    println!("{}", serde_json::to_string_pretty(&candidates)?);
    Ok(())
}

#[allow(clippy::struct_excessive_bools)]
struct ShazamCliOpts {
    api_key: Option<String>,
    endpoint: Option<String>,
    apply: bool,
    overwrite: bool,
    missing_only: bool,
    fetch_artwork: bool,
}

fn cmd_shazam(path: &Path, opts: ShazamCliOpts) -> Result<()> {
    let saved_cfg = ConfigStore::platform_default()
        .and_then(|store| store.load().ok())
        .unwrap_or_default();
    let resolved_key = opts
        .api_key
        .or_else(|| std::env::var("SHAZAM_API_KEY").ok())
        .filter(|k| !k.trim().is_empty())
        .unwrap_or_else(|| saved_cfg.providers.shazam_api_key.clone());
    if resolved_key.trim().is_empty() {
        bail!(
            "Shazam API key not configured. Pass --api-key, set SHAZAM_API_KEY, or configure it in MusicTag Settings."
        );
    }
    let resolved_endpoint = opts
        .endpoint
        .filter(|e| !e.trim().is_empty())
        .unwrap_or_else(|| saved_cfg.providers.shazam_endpoint.clone());
    let contact = if saved_cfg.providers.musicbrainz_contact.trim().is_empty() {
        "https://musictag.dev"
    } else {
        saved_cfg.providers.musicbrainz_contact.as_str()
    };

    let client = ShazamClient::new(&resolved_key, Some(&resolved_endpoint), contact)?;
    let (mut app, ids) = load_app(path, true)?;
    let target_ids: Vec<FileId> = if opts.missing_only {
        ids.into_iter()
            .filter(|id| {
                app.library().get(*id).is_some_and(|f| {
                    f.metadata
                        .title
                        .as_deref()
                        .is_none_or(|s| s.trim().is_empty())
                        || f.metadata.artists.is_empty()
                        || f.metadata
                            .album
                            .as_deref()
                            .is_none_or(|s| s.trim().is_empty())
                })
            })
            .collect()
    } else {
        ids
    };
    let mut matched_ids = Vec::new();

    for id in &target_ids {
        let Some(file) = app.library().get(*id).cloned() else {
            continue;
        };
        match client.recognize_and_enrich(&file.path, opts.apply && opts.fetch_artwork)? {
            Some(rec) => {
                println!(
                    "{} -> {} - {} (album: {})",
                    file.path.display(),
                    rec.best_match.artist.as_deref().unwrap_or("Unknown Artist"),
                    rec.best_match.title.as_deref().unwrap_or("Unknown Title"),
                    rec.best_match.album.as_deref().unwrap_or("-"),
                );
                if opts.apply {
                    let (updated, changed) =
                        apply_shazam_to_metadata(&file.metadata, &rec, opts.overwrite);
                    if changed > 0 {
                        app.update_file_metadata(*id, updated, "Identify track with Shazam");
                        matched_ids.push(*id);
                    }
                }
            }
            None => {
                println!("{} -> no Shazam match found", file.path.display());
            }
        }
    }

    if opts.apply && !matched_ids.is_empty() {
        let report = app.commit_files(&matched_ids, None);
        println!(
            "Applied Shazam tags to {} file(s), {} failure(s)",
            report.saved_tags,
            report.total_failures()
        );
        if report.total_failures() > 0 {
            bail!(
                "{} save failure(s) occurred while writing Shazam tags",
                report.total_failures()
            );
        }
    }
    Ok(())
}

fn cmd_clean(path: &Path, options: &TagCleanupOptions, dry_run: bool) -> Result<()> {
    let (mut app, ids) = load_app(path, true)?;
    let modified = app.apply_tag_cleanup_batch(&ids, options);
    if dry_run {
        println!(
            "[dry-run] Would clean up tags on {modified} of {} file(s)",
            ids.len()
        );
        return Ok(());
    }
    if modified == 0 {
        println!(
            "No junk tags or messy artist names found across {} file(s)",
            ids.len()
        );
        return Ok(());
    }
    let dirty_ids: Vec<FileId> = app
        .library()
        .all_files()
        .iter()
        .filter(|f| f.has_unsaved_changes())
        .map(|f| f.id)
        .collect();
    let report = app.commit_files(&dirty_ids, None);
    println!(
        "Cleaned {modified} file(s), saved {} tag(s), {} failure(s)",
        report.saved_tags,
        report.total_failures()
    );
    if report.total_failures() > 0 {
        bail!(
            "{} save failure(s) occurred while writing cleaned tags",
            report.total_failures()
        );
    }
    Ok(())
}

fn split_semi(s: &str) -> Vec<String> {
    s.split(';')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}
