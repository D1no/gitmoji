//! Read the selected record's direct issue relationships from GitHub.

use std::collections::HashSet;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::source::Target;
use crate::hosting::Client;

#[derive(Debug, Serialize)]
pub(super) struct Relations {
    pub(super) kind: &'static str,
    pub(super) records: Vec<RelatedIssue>,
}

#[derive(Debug, Deserialize, Serialize)]
pub(super) struct RelatedIssue {
    pub(super) url: String,
    pub(super) title: String,
    pub(super) state: String,
    pub(super) number: u64,
    #[serde(skip_serializing)]
    repository: RepositoryName,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RepositoryName {
    name_with_owner: String,
}

#[derive(Deserialize)]
struct Record {
    url: String,
    number: u64,
    related: Connection,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Connection {
    nodes: Vec<RelatedIssue>,
    total_count: usize,
    page_info: PageInfo,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageInfo {
    has_next_page: bool,
    end_cursor: Option<String>,
}

pub(super) fn fetch(
    client: &Client,
    repo: &str,
    number: u64,
    record_url: &str,
    is_pull: bool,
) -> Result<Relations> {
    fetch_pages(repo, number, record_url, is_pull, |query, variables| {
        client.graphql(query, variables)
    })
}

fn fetch_pages(
    repo: &str,
    number: u64,
    record_url: &str,
    is_pull: bool,
    mut graphql: impl FnMut(&str, &Value) -> Result<Value>,
) -> Result<Relations> {
    // The caller has already checked the REST URL against its configured host.
    let (host, _) = record_url
        .strip_prefix("https://")
        .and_then(|url| url.split_once('/'))
        .context("missing GitHub host in the selected record URL")?;
    let selected = Target::parse(record_url, host)?;
    ensure!(
        selected.repo.eq_ignore_ascii_case(repo)
            && selected.number == number
            && selected.is_pull == is_pull,
        "GitHub relation lookup does not match the selected record"
    );
    let (owner, name) = repo.split_once('/').context("use OWNER/REPO")?;
    let (parent_field, relation_field, kind) = if is_pull {
        ("pullRequest", "closingIssuesReferences", "closing_issues")
    } else {
        ("issue", "subIssues", "sub_issues")
    };
    let query = format!(
        "query($owner:String!, $name:String!, $number:Int!, $cursor:String) {{
            repository(owner:$owner, name:$name) {{
                nameWithOwner
                record: {parent_field}(number:$number) {{
                    number url
                    related: {relation_field}(first:100, after:$cursor) {{
                        totalCount pageInfo {{ hasNextPage endCursor }}
                        nodes {{ number url title state repository {{ nameWithOwner }} }}
                    }}
                }}
            }}
        }}"
    );
    let mut variables = json!({"owner":owner, "name":name, "number":number, "cursor":null});
    let mut seen_cursors = HashSet::new();
    let mut seen_records = HashSet::new();
    let mut expected_count = None;
    let mut records = Vec::new();
    loop {
        let mut page = graphql(&query, &variables)?;
        ensure!(
            page["repository"]["nameWithOwner"]
                .as_str()
                .is_some_and(|value| value.eq_ignore_ascii_case(repo)),
            "GitHub did not return the selected repository for related issues"
        );
        let parent: Record = serde_json::from_value(
            page.pointer_mut("/repository/record")
                .context("missing GitHub record for related issues")?
                .take(),
        )
        .context("incomplete GitHub record or related issues")?;
        ensure!(
            parent.number == number && Target::parse(&parent.url, host)? == selected,
            "GitHub returned a different parent for related issues"
        );
        let connection = parent.related;
        ensure!(
            *expected_count.get_or_insert(connection.total_count) == connection.total_count,
            "related issues changed during pagination; retry inspection"
        );
        ensure!(
            !connection.page_info.has_next_page || !connection.nodes.is_empty(),
            "empty GitHub related issue page before the last page"
        );
        for mut issue in connection.nodes {
            let target = Target::parse(&issue.url, host)?;
            ensure!(
                !target.is_pull
                    && target.number == issue.number
                    && target
                        .repo
                        .eq_ignore_ascii_case(&issue.repository.name_with_owner),
                "GitHub returned an inconsistent related issue URL"
            );
            ensure!(
                seen_records.insert((target.repo, target.number)),
                "duplicate GitHub related issue; retry inspection"
            );
            ensure!(
                !issue.title.trim().is_empty(),
                "empty GitHub related issue title"
            );
            ensure!(
                matches!(issue.state.as_str(), "OPEN" | "CLOSED"),
                "unknown GitHub related issue state"
            );
            issue.state.make_ascii_lowercase();
            records.push(issue);
        }
        if !connection.page_info.has_next_page {
            ensure!(
                records.len() == connection.total_count,
                "incomplete GitHub related issue listing; check access and retry inspection"
            );
            return Ok(Relations { kind, records });
        }
        ensure!(
            records.len() < connection.total_count,
            "GitHub returned inconsistent related issue pagination"
        );
        let cursor = connection
            .page_info
            .end_cursor
            .filter(|s| !s.is_empty())
            .context("missing GitHub related issue pagination cursor")?;
        ensure!(
            seen_cursors.insert(cursor.clone()),
            "repeated GitHub related issue pagination cursor"
        );
        variables["cursor"] = Value::String(cursor);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const ISSUE: &str = "https://github.com/Octo/Project/issues/11";
    const PR: &str = "https://github.com/Octo/Project/pull/11";

    fn node(repo: &str, number: u64) -> Value {
        json!({"url":format!("https://github.com/{repo}/issues/{number}"),
            "number":number,"title":"Related issue","state":"OPEN","repository":{"nameWithOwner":repo}})
    }

    fn page(parent: &str, nodes: Vec<Value>, count: usize, cursor: Option<&str>) -> Value {
        json!({"repository":{"nameWithOwner":"Octo/Project","record":{
            "url":parent,"number":11,"related":{"nodes":nodes,"totalCount":count,
                "pageInfo":{"hasNextPage":cursor.is_some(),"endCursor":cursor}}}}})
    }

    #[test]
    fn issue_pages_preserve_cross_repository_links_and_order() {
        let mut cursors = Vec::new();
        let relations = fetch_pages("octo/project", 11, ISSUE, false, |query, vars| {
            assert!(query.contains("record: issue(number:$number)"));
            assert!(query.contains("related: subIssues(first:100, after:$cursor)"));
            assert_eq!(vars["owner"], "octo");
            assert_eq!(vars["name"], "project");
            assert_eq!(vars["number"], 11);
            cursors.push(vars["cursor"].clone());
            Ok(if vars["cursor"].is_null() {
                page(ISSUE, vec![node("Octo/Project", 3)], 2, Some("next-page"))
            } else {
                page(ISSUE, vec![node("Other/Tracker", 3)], 2, None)
            })
        })
        .unwrap();
        assert_eq!(cursors, [Value::Null, json!("next-page")]);
        assert_eq!(
            serde_json::to_value(relations).unwrap(),
            json!({"kind":"sub_issues","records":[
            {"url":"https://github.com/Octo/Project/issues/3","title":"Related issue","state":"open","number":3},
            {"url":"https://github.com/Other/Tracker/issues/3","title":"Related issue","state":"open","number":3}]})
        );
    }

    #[test]
    fn pull_requests_use_the_host_closing_issue_connection() {
        let result = fetch_pages("octo/project", 11, PR, true, |query, _| {
            assert!(query.contains("record: pullRequest(number:$number)"));
            assert!(query.contains("related: closingIssuesReferences(first:100, after:$cursor)"));
            Ok(page(PR, vec![], 0, None))
        })
        .unwrap();
        assert_eq!(
            serde_json::to_value(result).unwrap(),
            json!({"kind":"closing_issues","records":[]})
        );
    }

    #[test]
    fn unavailable_incomplete_and_misrouted_responses_fail_inspection() {
        for (pointer, replacement) in [
            ("/repository", Value::Null),
            ("/repository/nameWithOwner", json!("other/project")),
            ("/repository/record", Value::Null),
            ("/repository/record/number", json!(12)),
            ("/repository/record/url", json!(PR)),
            (
                "/repository/record/url",
                json!("https://github.com/other/project/issues/11"),
            ),
            ("/repository/record/related", Value::Null),
            ("/repository/record/related/nodes", Value::Null),
            ("/repository/record/related/nodes/0", Value::Null),
            (
                "/repository/record/related/nodes/0/url",
                json!("https://other.test/octo/project/issues/3"),
            ),
            (
                "/repository/record/related/nodes/0/url",
                json!("https://github.com/octo/project/pull/3"),
            ),
            ("/repository/record/related/nodes/0/number", json!(7)),
            (
                "/repository/record/related/nodes/0/repository/nameWithOwner",
                json!("other/tracker"),
            ),
            ("/repository/record/related/nodes/0/state", json!("UNKNOWN")),
            ("/repository/record/related/nodes/0/title", json!(" ")),
            ("/repository/record/related/pageInfo", Value::Null),
            (
                "/repository/record/related/pageInfo/hasNextPage",
                json!(true),
            ),
            ("/repository/record/related/totalCount", json!(2)),
        ] {
            let mut response = page(ISSUE, vec![node("octo/project", 3)], 1, None);
            *response.pointer_mut(pointer).unwrap() = replacement;
            assert!(
                fetch_pages(
                    "octo/project",
                    11,
                    ISSUE,
                    false,
                    |_, _| Ok(response.clone())
                )
                .is_err(),
                "{pointer}"
            );
        }
    }

    #[test]
    fn inconsistent_second_pages_fail_the_whole_listing() {
        for next in [
            page(PR, vec![node("octo/project", 2)], 3, None),
            page(ISSUE, vec![node("octo/project", 1)], 3, None),
            page(ISSUE, vec![node("octo/project", 2)], 2, None),
            page(ISSUE, vec![node("octo/project", 2)], 3, Some("cursor")),
        ] {
            let mut pages = [
                page(ISSUE, vec![node("octo/project", 1)], 3, Some("cursor")),
                next,
            ]
            .into_iter();
            assert!(
                fetch_pages("octo/project", 11, ISSUE, false, |_, _| Ok(pages
                    .next()
                    .unwrap()))
                .is_err()
            );
        }
    }
}
