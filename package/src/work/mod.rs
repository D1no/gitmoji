//! Authoring guidance and read-only observations from a single work record.

mod relations;
mod source;
mod tasks;

use std::fs;
use std::io::{self, Read, Write};
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Args, Subcommand};
use serde::Serialize;

pub(crate) const GUIDE: &str = include_str!("../../../skills/gitmoji/references/work-authoring.md");

#[derive(Args)]
pub(crate) struct WorkArgs {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print the installed issue and pull request authoring guide.
    Guide,
    /// Read an issue or pull request body, or Markdown on stdin, and list its recorded tasks.
    Inspect(Inspect),
}

#[derive(Args)]
struct Inspect {
    /// Canonical GitHub issue or pull request URL.
    #[arg(conflicts_with = "file")]
    url: Option<String>,
    /// Read this Markdown file instead of stdin.
    #[arg(long, value_name = "PATH")]
    file: Option<PathBuf>,
    /// Trusted GitHub hostname for credentials (default GH_HOST or github.com).
    #[arg(long, requires = "url", conflicts_with = "file")]
    hostname: Option<String>,
    /// Include GitHub's visible direct sub-issues or closing issues for this record.
    #[arg(long, requires = "url", conflicts_with = "file")]
    related: bool,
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
    Hosted {
        kind: String,
        url: String,
        title: String,
        state: String,
        updated_at: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        state_reason: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        labels: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        merged: Option<bool>,
    },
}

#[derive(Serialize)]
struct Inspection {
    source: Source,
    tasks: Vec<tasks::Task>,
    #[serde(skip_serializing_if = "Option::is_none")]
    relations: Option<relations::Relations>,
    #[serde(skip_serializing_if = "Option::is_none")]
    body: Option<String>,
}

impl Inspect {
    fn read(self) -> Result<Inspection> {
        let (source, body, relations) = if let Some(url) = &self.url {
            let record = source::fetch(url, self.hostname.as_deref(), self.related)?;
            let origin = Source::Hosted {
                kind: record.kind,
                url: record.url,
                title: record.title,
                state: record.state,
                updated_at: record.updated_at,
                merged: record.merged,
                state_reason: record.state_reason,
                labels: record.labels,
            };
            (origin, record.body, record.relations)
        } else if let Some(path) = &self.file {
            let body = fs::read_to_string(path)
                .with_context(|| format!("could not read Markdown from {}", path.display()))?;
            (
                Source::Local {
                    kind: "file",
                    path: Some(path.display().to_string()),
                },
                body,
                None,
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
                None,
            )
        };
        Ok(Inspection {
            tasks: tasks::collect(&body),
            source,
            relations,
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
            Source::Hosted {
                url,
                title,
                state,
                updated_at,
                merged,
                state_reason,
                labels,
                ..
            } => {
                let display_state = if *merged == Some(true) {
                    "merged"
                } else {
                    state.as_str()
                };
                write!(out, "{} ({display_state}", printable(title))?;
                if let Some(reason) = state_reason {
                    write!(out, ", {}", printable(reason))?;
                }
                writeln!(out, ")")?;
                writeln!(out, "Source: {url}\nRecord updated: {updated_at}")?;
                if let Some(names) = labels.as_ref().filter(|names| !names.is_empty()) {
                    writeln!(out, "Labels: {}", printable(&names.join(", ")))?;
                }
            }
        }
        if self.tasks.is_empty() {
            writeln!(
                out,
                "No Markdown checklist items. Requirements may appear in the text."
            )?;
        } else {
            let mut headings: &[String] = &[];
            for item in &self.tasks {
                if headings != item.headings.as_slice() {
                    headings = &item.headings;
                    if !headings.is_empty() {
                        writeln!(out, "{}", printable(&headings.join(" › ")))?;
                    }
                }
                let mark = if item.checked { 'x' } else { ' ' };
                write!(out, "L{}", item.line)?;
                if let Some(parent) = item.parent_line {
                    write!(out, " (under L{parent})")?;
                }
                writeln!(out, " [{mark}] {}", printable(&item.text))?;
            }
        }
        if let Some(relations) = &self.relations {
            let label = if relations.kind == "sub_issues" {
                "Visible sub-issues"
            } else {
                "Visible closing issues"
            };
            writeln!(out, "{label} ({})", relations.records.len())?;
            for record in &relations.records {
                writeln!(
                    out,
                    "{} ({}) {}",
                    record.url,
                    record.state,
                    printable(&record.title)
                )?;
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
        Command::Guide => stdout.write_all(GUIDE.as_bytes())?,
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
