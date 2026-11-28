use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use serde::Serialize;
use std::ops::Range;

#[derive(Serialize)]
pub(super) struct Task {
    pub(super) checked: bool,
    pub(super) text: String,
    pub(super) line: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) parent_line: Option<usize>,
}

struct ActiveTask {
    index: usize,
    from: usize,
}

// CommonMark accepts LF, CRLF, and bare CR as a single line ending.
fn line_ends(text: &str) -> impl Iterator<Item = usize> {
    text.match_indices(['\r', '\n']).filter_map(|(offset, c)| {
        let end = offset + 1;
        (c == "\n" || !text[end..].starts_with('\n')).then_some(end)
    })
}

// Parser offsets can omit the child's indentation and include blank lines
// before the parent's next paragraph. Cut only the child's source lines.
fn child_lines(body: &str, range: Range<usize>) -> Range<usize> {
    let line_start = body[..range.start].rfind(['\r', '\n']).map_or(0, |i| i + 1);
    let start = if body[line_start..range.start]
        .bytes()
        .all(|b| matches!(b, b' ' | b'\t'))
    {
        line_start
    } else {
        range.start
    };
    let last_content = range.start + body[range.clone()].trim_ascii_end().len();
    let end = line_ends(&body[last_content..range.end])
        .next()
        .map_or(range.end, |n| last_content + n);
    start..end
}

pub(super) fn collect(body: &str) -> Vec<Task> {
    let mut tasks: Vec<Task> = Vec::new();
    let mut items: Vec<Option<ActiveTask>> = Vec::new();
    let mut quote_depth = 0;
    let mut counted_to = 0;
    let mut line = 1;
    let mut parent_line = None;
    let parser = Parser::new_ext(body, Options::ENABLE_TASKLISTS | Options::ENABLE_GFM);

    for (event, range) in parser.into_offset_iter() {
        match event {
            Event::Start(Tag::BlockQuote(_)) => quote_depth += 1,
            Event::End(TagEnd::BlockQuote(_)) => quote_depth -= 1,
            _ if quote_depth > 0 => continue,
            Event::Start(Tag::Item) => items.push(None),
            Event::TaskListMarker(checked) => {
                let Some(item) = items.last_mut() else {
                    continue;
                };
                line += line_ends(&body[counted_to..range.start]).count();
                counted_to = range.end;
                *item = Some(ActiveTask {
                    index: tasks.len(),
                    from: range.end,
                });
                tasks.push(Task {
                    checked,
                    text: String::new(),
                    line,
                    parent_line,
                });
                parent_line = Some(line);
            }
            Event::Start(Tag::List(_)) => {
                if let Some(Some(active)) = items.last_mut() {
                    let child = child_lines(body, range);
                    tasks[active.index]
                        .text
                        .push_str(&body[active.from..child.start]);
                    active.from = child.end;
                }
            }
            Event::End(TagEnd::Item) => {
                if let Some(Some(active)) = items.pop() {
                    let task = &mut tasks[active.index];
                    parent_line = task.parent_line;
                    let text = &mut task.text;
                    text.push_str(&body[active.from..range.end]);
                    text.truncate(text.trim_ascii_end().len());
                    text.drain(..text.len() - text.trim_ascii_start().len());
                }
            }
            _ => {}
        }
    }
    tasks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(body: &str) -> Vec<(bool, String, usize)> {
        collect(body)
            .into_iter()
            .map(|t| (t.checked, t.text, t.line))
            .collect()
    }

    #[test]
    fn nested_items_keep_source_order_and_their_own_markdown() {
        let body = concat!(
            "Checklist\r\n\r\n",
            "1. [ ] **Port** [café](https://example.org)\r\n",
            "   with `--all`  \r\n",
            "   and \\*literal\\*.\r\n",
            "   - [X] Child\r\n",
            "     1. [ ] Grandchild\r\n\r\n",
            "   A final *parent* paragraph.\r\n",
            "2. [x] Done\r\n",
        );
        assert_eq!(rows(body), [
            (false, "**Port** [café](https://example.org)\r\n   with `--all`  \r\n   and \\*literal\\*.\r\n\r\n   A final *parent* paragraph.".into(), 3),
            (true, "Child".into(), 6),
            (false, "Grandchild".into(), 7),
            (true, "Done".into(), 10),
        ]);
    }

    #[test]
    fn parent_line_follows_the_nearest_enclosing_task_across_ordinary_items() {
        let body = concat!(
            "- [ ] Parent\n",
            "  - A group\n",
            "    - [x] Child\n",
            "      - [ ] Grandchild\n",
            "  - [ ] Sibling\n",
            "- [ ] Independent\n",
        );
        let ancestry: Vec<_> = collect(body)
            .iter()
            .map(|t| (t.line, t.parent_line))
            .collect();
        assert_eq!(
            ancestry,
            [
                (1, None),
                (3, Some(1)),
                (4, Some(3)),
                (5, Some(1)),
                (6, None)
            ]
        );
    }

    #[test]
    fn mixed_line_endings_preserve_physical_lines_and_the_parent_paragraph_break() {
        let body = "Intro\r\n\n- [ ] Parent\r  * [x] Child\r\r  Parent again\r- [x] Last";
        assert_eq!(
            rows(body),
            [
                (false, "Parent\r\r  Parent again".into(), 3),
                (true, "Child".into(), 4),
                (true, "Last".into(), 7)
            ]
        );
    }

    #[test]
    fn only_markdown_task_items_count() {
        let body = concat!(
            "> > - [x] quoted\n\n",
            "<!--\n- [ ] commented\n-->\n\n",
            "~~~md\n- [ ] fenced\n~~~\n\n",
            "    - [ ] indented code\n\n",
            "Inline `- [ ] code` and [x] prose.\n\n",
            "- \\[x] escaped\n",
            "- plain parent\n",
            "  + [ ] nested\n",
            "  + [x]\n",
        );
        assert_eq!(
            rows(body),
            [(false, "nested".into(), 17), (true, "".into(), 18)]
        );
    }
}
