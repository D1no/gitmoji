# Write issues and pull requests a colleague can act on

The reader comes from a neighbouring team, scans a list, opens one record and decides what to do with it. This guide offers a few decisions to make for that reader. It sets no required sections, no length limits and no rules of grammar. The author and the reviewer keep the editorial judgment.

## Issue or pull request

An **issue** says what is wrong, wanted or undecided, and what would settle it. A **pull request** says what this branch delivers and where someone can look at it. With the same scope they can share a title. When the branch delivers a part, the pull request names that part.

| | Issue | Pull request |
|---|---|---|
| Title | Invoice export stops at 10,000 rows | Export invoices in pages of 5,000 rows |
| Opening | An account with 12,400 invoices gets a file with 10,000 rows and no warning. Smaller accounts export completely. | The export now writes pages of 5,000 rows until the account is done. Tried on the staging copy of an account with 12,400 invoices. |

## Does it need changing?

Leave a title that gets the right person to the right record, and an opening that is clear and still true. Check it against the record as it stands today: a well-written paragraph can state something that was later disproved or overtaken.

When you do edit:

- Keep the names a colleague would search for or sees on screen, and the words that change the promise ("on Android", "for draft orders").
- Keep the relations the record already has (`Closes #12`, `Part of #12`).
- Give a test, a deployment or a later check the status the record gives it. Leave unverified outcomes open.
- Leave the bracketed tags at the start of a pull request title to the Gitmoji title workflow.

## What the opening adds

Give the fact the title leaves out and the reader needs first. For a failure that is usually the condition under which it fails. For a proposal it is the open choice, with its options and who decides. For a pull request it is what a person can inspect: a design file, a shared component, a running screen, a test run.

For example, an issue titled **Choose what the delivery badge shows before carrier confirmation** could open with “We have an estimate before the carrier confirms the day. Should the badge show ‘Estimated Friday’ or wait until there is a confirmed date?” A later pull request can name the option it implements.

Acceptance, where the work has one, is something a person can observe: "A cancelled order shows its original invoice number on the customer page."

In a checklist, a tick records that somebody said so. Where it matters, put the observation beside it: "Export completes for 12,400 invoices (staging, 14 May)". For a box that stays open, say whether the work moved, was dropped or is waiting.

## Parts and handing back

Link a partial pull request with `Part of #123` and keep `Closes #123` for the one meant to complete the issue. Give a slice its own sub-issue when it needs its own owner, discussion or timing, and keep the outcome of the whole on the parent. If a decision outlives the pull request, link the issue where its owner will pick it up.

Before the closing pull request lands, read the issue again. If acceptance depends on a production check after merge, keep the issue open for that check or link the follow-up that owns it. Then hand back in a sentence or two: what is established, what remains, and what triggers the remaining check.

> Paged export is on trunk. The progress message moved to #218. The first full nightly export runs on the 20th. We’ll use its log to decide whether to close the issue.

The person or agent holding the issue decides whether it is accepted. Leave a clear existing disposition alone. On a closed issue or on someone else's text, add a short comment.

## Project names

Pair an internal nickname with the word a newcomer would search for: "Harbor (the partner sign-in page)". If the project already keeps a glossary, link the term to it.

Use an existing label when several records belong in the same queue: a payments team might follow `billing` across issues and PRs. Keep the particular change in the title. “Preserve the invoice number on cancelled orders” is still searchable when someone encounters it outside that queue.

## Check a draft as an agent

```sh
gitmoji work inspect < draft.md
gitmoji work inspect --file draft.md
gitmoji work inspect 'https://github.com/OWNER/REPO/issues/42' --related --json
```

The command reads standard input, a local file, or the canonical URL of an issue or pull request on a host you trust. `--related` adds the direct sub-issues of an issue or the issues a pull request closes, as the host reports them. `--body` shows the original Markdown. It reports what it observes and changes nothing. An unreadable source ends with an error. A list with no visible sub-issues does not show that the work is complete.

Sign an agent-written description with `gitmoji comment sign`. The Gitmoji skill explains signing and pull request titles.
