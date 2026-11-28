//! Read issue and pull request descriptions from their canonical web URLs.

use anyhow::{Context, Result, bail, ensure};
use chrono::DateTime;
use serde_json::Value;

use super::relations;
use crate::hosting::{Client, permalink_host, positive_id, repository_permalink};

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Target {
    pub(super) repo: String,
    pub(super) number: u64,
    pub(super) is_pull: bool,
}

impl Target {
    pub(super) fn parse(url: &str, host: &str) -> Result<Self> {
        let (repo, path) = repository_permalink(url, host)?;
        let (section, id) = path
            .split_once('/')
            .context("use an issue or pull request URL")?;
        let is_pull = match section {
            "issues" => false,
            "pull" => true,
            _ => bail!("use an issue or pull request URL"),
        };
        let number = positive_id(id).context("use a canonical issue or pull request URL")?;
        Ok(Self {
            repo,
            number,
            is_pull,
        })
    }
}

pub(super) struct Record {
    pub(super) url: String,
    pub(super) kind: String,
    pub(super) title: String,
    pub(super) state: String,
    pub(super) state_reason: Option<String>,
    pub(super) labels: Option<Vec<String>>,
    pub(super) merged: Option<bool>,
    pub(super) updated_at: String,
    pub(super) body: String,
    pub(super) relations: Option<relations::Relations>,
}

fn record(target: &Target, host: &str, post: &Value) -> Result<Record> {
    let url = post["html_url"]
        .as_str()
        .context("missing GitHub permalink")?;
    ensure!(
        Target::parse(url, host)? == *target && post["number"].as_u64() == Some(target.number),
        "GitHub returned a different issue or pull request"
    );
    // GitHub also returns pull requests through the issues endpoint.
    ensure!(
        post.get("pull_request").is_none(),
        "GitHub returned an issue-shaped pull request"
    );
    let merged = if target.is_pull {
        ensure!(
            post["base"]["repo"]["full_name"]
                .as_str()
                .is_some_and(|repo| repo.eq_ignore_ascii_case(&target.repo)),
            "GitHub returned a pull request with an unknown or different base repository"
        );
        Some(
            post["merged"]
                .as_bool()
                .context("unknown GitHub pull request merge status")?,
        )
    } else {
        None
    };
    let title = post["title"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .context("missing GitHub title")?;
    let state = post["state"]
        .as_str()
        .filter(|s| matches!(*s, "open" | "closed"))
        .context("invalid GitHub state")?;
    let state_reason = match (target.is_pull, post.get("state_reason")) {
        (true, _) | (false, None | Some(Value::Null)) => None,
        (false, Some(Value::String(reason))) if !reason.trim().is_empty() => Some(reason.clone()),
        _ => bail!("invalid GitHub issue state reason"),
    };
    // A partial label list would make missing names look like unapplied labels.
    let labels = post["labels"].as_array().and_then(|labels| {
        labels
            .iter()
            .map(|label| {
                label
                    .as_str()
                    .or_else(|| label["name"].as_str())
                    .filter(|name| !name.trim().is_empty())
                    .map(str::to_owned)
            })
            .collect()
    });
    let updated_at = post["updated_at"]
        .as_str()
        .context("missing GitHub update timestamp")?;
    DateTime::parse_from_rfc3339(updated_at).context("invalid GitHub update timestamp")?;
    let body = match post.get("body") {
        Some(Value::String(body)) => body.as_str(),
        Some(Value::Null) => "",
        _ => bail!("GitHub returned no raw Markdown body"),
    };
    Ok(Record {
        url: url.to_owned(),
        kind: if target.is_pull {
            "pull_request"
        } else {
            "issue"
        }
        .to_owned(),
        title: title.to_owned(),
        state: state.to_owned(),
        state_reason,
        labels,
        merged,
        updated_at: updated_at.to_owned(),
        body: body.to_owned(),
        relations: None,
    })
}

pub(super) fn fetch(url: &str, hostname: Option<&str>, related: bool) -> Result<Record> {
    let host = permalink_host(hostname);
    let target = Target::parse(url, &host)?;
    let client = Client::new(&host, &target.repo)?;
    let post = if target.is_pull {
        client.get_pull(target.number)?
    } else {
        client.get(&format!("issues/{}", target.number))?
    };
    let mut record = record(&target, &host, &post)?;
    if related {
        record.relations = Some(relations::fetch(
            &client,
            &target.repo,
            target.number,
            &record.url,
            target.is_pull,
        )?);
    }
    Ok(record)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const HOST: &str = "github.com";
    const URL: &str = "https://github.com/Octo/Project/issues/42";

    fn issue() -> Value {
        json!({"html_url":URL, "number":42, "title":"Inspect a work order",
               "state":"open", "updated_at":"2026-11-26T09:00:00Z", "body":"raw\r\nMarkdown\n"})
    }

    #[test]
    fn selector_accepts_only_repository_issue_or_pull_description_urls() {
        for url in [
            "http://github.com/octo/project/issues/42",
            "https://github.com@elsewhere.example/octo/project/issues/42",
            "https://elsewhere.example/octo/project/issues/42",
            "https://github.com/octo/../issues/42",
            "https://github.com/octo/p%2Fr/issues/42",
            "https://github.com/octo/project/pulls/42",
            "https://github.com/octo/project/issues/0",
            "https://github.com/octo/project/issues/042",
            "https://github.com/octo/project/issues/+42",
            "https://github.com/octo/project/issues/42/",
            "https://github.com/octo/project/issues/42#issue-42",
            "https://github.com/octo/project/issues/42#issuecomment-42",
            "https://github.com/octo/project/pull/42/files",
            "https://github.com/octo/project/issues/42?query=elsewhere",
        ] {
            assert!(Target::parse(url, HOST).is_err(), "{url}");
        }
    }

    #[test]
    fn source_is_bound_to_kind_number_canonical_repository_and_host() -> Result<()> {
        let target = Target::parse(URL, HOST)?;
        let mut post = issue();
        for url in [
            "https://github.com/octo/project/pull/42",
            "https://github.com/octo/project/issues/43",
            "https://github.com/octo/other/issues/42",
            "https://elsewhere.example/octo/project/issues/42",
            "https://github.com/octo/project/issues/42#",
        ] {
            post["html_url"] = json!(url);
            assert!(record(&target, HOST, &post).is_err(), "{url}");
        }
        post["html_url"] = json!(URL);
        post["number"] = json!(43);
        assert!(record(&target, HOST, &post).is_err());
        post["number"] = json!(42);
        post["pull_request"] = json!({});
        assert!(record(&target, HOST, &post).is_err());
        Ok(())
    }

    #[test]
    fn pull_binds_the_base_repository_and_accepts_an_empty_description() -> Result<()> {
        let host = "git.example.test:8443";
        let url = format!("https://{host}/Octo/Project/pull/42");
        let target = Target::parse(&url, host)?;
        let mut post = issue();
        post["html_url"] = json!(url);
        post["body"] = Value::Null;
        post["state_reason"] = json!("not_planned");
        post["merged"] = json!(false);
        post["base"] = json!({"repo":{"full_name":"octo/other"}});
        assert!(record(&target, host, &post).is_err());
        post["base"]["repo"]["full_name"] = json!("octo/PROJECT");
        let pull = record(&target, host, &post)?;
        assert_eq!(pull.kind, "pull_request");
        assert_eq!(pull.state_reason, None);
        assert_eq!(pull.body, "");
        Ok(())
    }

    #[test]
    fn closed_pull_requests_report_the_observed_merge_outcome() -> Result<()> {
        let url = "https://github.com/Octo/Project/pull/42";
        let target = Target::parse(url, HOST)?;
        let mut post = issue();
        post["html_url"] = json!(url);
        post["base"] = json!({"repo":{"full_name":"octo/project"}});
        post["state"] = json!("closed");
        assert!(record(&target, HOST, &post).is_err());
        post["merged"] = json!("false");
        assert!(record(&target, HOST, &post).is_err());
        for merged in [false, true] {
            post["merged"] = json!(merged);
            assert_eq!(record(&target, HOST, &post)?.merged, Some(merged));
        }
        Ok(())
    }

    #[test]
    fn closed_issue_preserves_the_reported_state_reason_when_available() -> Result<()> {
        let target = Target::parse(URL, HOST)?;
        let mut post = issue();
        post["state"] = json!("closed");
        assert_eq!(record(&target, HOST, &post)?.state_reason, None);
        post["state_reason"] = Value::Null;
        assert_eq!(record(&target, HOST, &post)?.state_reason, None);
        post["state_reason"] = json!("not_planned");
        assert_eq!(
            record(&target, HOST, &post)?.state_reason.as_deref(),
            Some("not_planned")
        );
        Ok(())
    }

    #[test]
    fn labels_preserve_host_order_and_distinguish_empty_from_unavailable() -> Result<()> {
        let target = Target::parse(URL, HOST)?;
        let mut post = issue();
        assert_eq!(record(&target, HOST, &post)?.labels, None);
        post["labels"] = json!([]);
        assert_eq!(record(&target, HOST, &post)?.labels, Some(vec![]));
        post["labels"] = json!([{"name":"team: docs"}, "Priority"]);
        assert_eq!(
            record(&target, HOST, &post)?.labels,
            Some(vec!["team: docs".into(), "Priority".into()])
        );
        for malformed in [json!(null), json!("bug"), json!([{"name":"bug"}, {}])] {
            post["labels"] = malformed;
            assert_eq!(record(&target, HOST, &post)?.labels, None);
        }
        Ok(())
    }

    #[test]
    fn issue_requires_complete_metadata_and_preserves_raw_markdown() -> Result<()> {
        let target = Target::parse(URL, HOST)?;
        let mut post = issue();
        assert_eq!(record(&target, HOST, &post)?.merged, None);
        assert_eq!(record(&target, HOST, &post)?.body, "raw\r\nMarkdown\n");
        post["body"] = json!("");
        assert_eq!(record(&target, HOST, &post)?.body, "");
        for key in ["number", "html_url", "title", "state", "updated_at", "body"] {
            let mut incomplete = issue();
            incomplete.as_object_mut().context("fixture")?.remove(key);
            assert!(record(&target, HOST, &incomplete).is_err(), "{key}");
        }
        for (key, value) in [
            ("updated_at", json!("invalid")),
            ("title", json!(" ")),
            ("state", json!("invalid")),
            ("body", json!(false)),
        ] {
            let mut invalid = issue();
            invalid[key] = value;
            assert!(record(&target, HOST, &invalid).is_err(), "{key}");
        }
        Ok(())
    }
}
