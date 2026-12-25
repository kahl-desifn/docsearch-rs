//! docsearch-rs: index a docs tree, search it, or serve a search box.

use std::io::Write;
use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};

use docsearch_rs::{index, server};

#[derive(Parser)]
#[command(
    name = "docsearch-rs",
    version,
    about = "Offline search over a Markdown/HTML docs tree"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Build or rebuild the index from a directory
    Index {
        /// Directory to walk
        dir: PathBuf,
        /// Where the index lives
        #[arg(long, default_value = "docsearch.db")]
        db: PathBuf,
        /// Print the result as JSON
        #[arg(long)]
        json: bool,
    },
    /// Search the index
    Search {
        /// What to look for
        query: String,
        #[arg(long, default_value = "docsearch.db")]
        db: PathBuf,
        #[arg(long, default_value_t = 10)]
        limit: usize,
        #[arg(long)]
        json: bool,
    },
    /// Serve a search box on loopback
    Serve {
        #[arg(long, default_value = "docsearch.db")]
        db: PathBuf,
        #[arg(long, default_value_t = 8080)]
        port: u16,
    },
    /// Show how many documents the index holds
    Stats {
        #[arg(long, default_value = "docsearch.db")]
        db: PathBuf,
        #[arg(long)]
        json: bool,
    },
}

/// Write to stdout, treating a closed pipe (`| head`) as a normal end of work
/// rather than a panic.
fn out(text: &str) -> Result<()> {
    let mut stdout = std::io::stdout().lock();
    match stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush())
    {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        Err(err) => Err(err.into()),
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Index { dir, db, json } => {
            let mut conn = index::open(&db)?;
            let stats = index::build(&mut conn, &dir)?;
            if json {
                out(&format!("{}\n", serde_json::to_string_pretty(&stats)?))?;
            } else {
                out(&format!(
                    "indexed {} of {} file(s), {} skipped, {:.1} MiB of text -> {}\n",
                    stats.files_indexed,
                    stats.files_seen,
                    stats.skipped,
                    stats.bytes as f64 / (1024.0 * 1024.0),
                    db.display()
                ))?;
            }
        }
        Command::Search {
            query,
            db,
            limit,
            json,
        } => {
            let conn = index::open(&db)?;
            let hits = index::search(&conn, &query, limit)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&hits)?);
            } else if hits.is_empty() {
                println!("no match for {query:?}");
            } else {
                for (i, hit) in hits.iter().enumerate() {
                    println!(
                        "{}. {}{}",
                        i + 1,
                        hit.title,
                        if hit.fuzzy { "  [fuzzy]" } else { "" }
                    );
                    println!("   {}", hit.path);
                    println!("   {}", hit.snippet);
                }
            }
        }
        Command::Serve { db, port } => server::serve(db, port)?,
        Command::Stats { db, json } => {
            let conn = index::open(&db)?;
            let count = index::count(&conn)?;
            if json {
                out(&format!("{}\n", serde_json::json!({ "documents": count })))?;
            } else {
                out(&format!("{count} document(s) in {}\n", db.display()))?;
            }
        }
    }
    Ok(())
}
