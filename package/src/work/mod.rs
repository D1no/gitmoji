//! Authoring guidance and read-only observations from a single work record.

mod tasks;

use std::fs;
use std::io::{self, Read, Write};
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Args, Subcommand};
use serde::Serialize;

#[derive(Args)]
pub(crate) struct WorkArgs {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Read a Markdown file or stdin and list the recorded tasks.
    Inspect(Inspect),
}

#[derive(Args)]
struct Inspect {
    /// Read this Markdown file instead of stdin.
    #[arg(long, value_name = "PATH")]
    file: Option<PathBuf>,
    /// Include the source Markdown body.
    #[arg(long)]
    body: bool,
    /// Emit structured observations as JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Serialize)]
#[serde(untagged)]
enum Source {
    Local {
        kind: &'static str,
        #[serde(skip_serializing_if = "Option::is_none")]
        path: Option<String>,
    },
}

#[derive(Serialize)]
struct Inspection {
    source: Source,
    tasks: Vec<tasks::Task>,
    #[serde(skip_serializing_if = "Option::is_none")]
    body: Option<String>,
}

impl Inspect {
    fn read(self) -> Result<Inspection> {
        let (source, body) = if let Some(path) = &self.file {
            let body = fs::read_to_string(path)
                .with_context(|| format!("could not read Markdown from {}", path.display()))?;
            (
                Source::Local {
                    kind: "file",
                    path: Some(path.display().to_string()),
                },
                body,
            )
        } else {
            let mut body = String::new();
            io::stdin()
                .read_to_string(&mut body)
                .context("could not read Markdown from stdin")?;
            (
                Source::Local {
                    kind: "stdin",
                    path: None,
                },
                body,
            )
        };
        Ok(Inspection {
            tasks: tasks::collect(&body),
            source,
            body: self.body.then_some(body),
        })
    }
}

fn printable(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}

impl Inspection {
    fn write(&self, out: &mut impl Write) -> Result<()> {
        match &self.source {
            Source::Local { kind, path } => {
                writeln!(
                    out,
                    "Source: {}",
                    printable(path.as_deref().unwrap_or(kind))
                )?;
            }
        }
        if self.tasks.is_empty() {
            writeln!(out, "No recorded task items.")?;
        } else {
            for item in &self.tasks {
                let mark = if item.checked { 'x' } else { ' ' };
                write!(out, "L{}", item.line)?;
                if let Some(parent) = item.parent_line {
                    write!(out, " (under L{parent})")?;
                }
                writeln!(out, " [{mark}] {}", printable(&item.text))?;
            }
        }
        if let Some(body) = &self.body {
            writeln!(out, "\nSource Markdown:\n{}", printable(body))?;
        }
        Ok(())
    }
}

pub(crate) fn run(args: WorkArgs) -> Result<()> {
    let mut stdout = io::stdout().lock();
    match args.command {
        Command::Inspect(options) => {
            let json = options.json;
            let report = options.read()?;
            if json {
                serde_json::to_writer(&mut stdout, &report)?;
                writeln!(stdout)?;
            } else {
                report.write(&mut stdout)?;
            }
        }
    }
    Ok(())
}
