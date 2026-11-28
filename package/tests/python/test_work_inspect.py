"""Inspect a hosted PR through the shipped CLI and a local GitHub Enterprise fixture."""

from http.server import BaseHTTPRequestHandler
import json
import os
import subprocess
import unittest

from hosted_tls import LocalTlsFixture, read_request_body


PULL_PATH = "/api/v3/repos/octo/demo/pulls/42"
GRAPHQL_PATH = "/api/graphql"


class WorkHost(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def respond(self, value):
        body = json.dumps(value).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def authorized(self):
        self.server.requests.append((self.command, self.path))
        if self.headers.get("Authorization") == "Bearer inspect-fixture":
            return True
        self.send_error(403)
        return False

    def do_GET(self):
        if self.authorized():
            if self.path != PULL_PATH:
                return self.send_error(404)
            self.respond(self.server.pull)

    def do_POST(self):
        if self.authorized():
            if self.path != GRAPHQL_PATH:
                return self.send_error(404)
            self.server.query = json.loads(read_request_body(self))
            self.respond(self.server.graphql)


class WorkInspect(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tls = LocalTlsFixture(WorkHost)
        cls.addClassCleanup(cls.tls.close)
        cls.host = f"localhost:{cls.tls.port}"

    def setUp(self):
        self.server = self.tls.server
        self.server.requests = []
        self.url = f"https://{self.host}/Octo/Demo/pull/42"
        self.server.pull = {
            "html_url": self.url, "number": 42, "title": "Ship preview", "state": "closed",
            "merged": True, "updated_at": "2026-01-02T03:04:05Z", "base": {"repo": {"full_name": "Octo/Demo"}},
            "body": "## Acceptance\n\n- [x] Render preview\n",
        }

    def inspect(self, *args):
        return subprocess.run(
            ["gitmoji", "work", "inspect", self.url.lower(), "--hostname", self.host, "--json", *args],
            env={**os.environ, "GH_ENTERPRISE_TOKEN": "inspect-fixture", "SSL_CERT_FILE": str(self.tls.ca_crt),
                 "NO_PROXY": "localhost", "no_proxy": "localhost"},
            capture_output=True, text=True, timeout=15,
        )

    def test_default_reads_just_the_pr_and_reports_merged_state(self):
        result = self.inspect()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.server.requests, [("GET", PULL_PATH)])
        self.assertEqual(json.loads(result.stdout), {
            "source": {"kind": "pull_request", "url": self.url, "title": "Ship preview", "state": "closed",
                       "merged": True, "updated_at": "2026-01-02T03:04:05Z"},
            "tasks": [{"line": 3, "text": "Render preview", "checked": True, "headings": ["Acceptance"]}],
        })

    def test_related_reads_the_pr_closing_issues_across_repositories(self):
        issue_url = f"https://{self.host}/Other/Tracker/issues/7"
        related = {"nodes": [{"url": issue_url, "number": 7, "title": "Track previews", "state": "CLOSED",
                              "repository": {"nameWithOwner": "Other/Tracker"}}],
                   "totalCount": 1, "pageInfo": {"hasNextPage": False, "endCursor": "last"}}
        self.server.graphql = {"data": {"repository": {"nameWithOwner": "Octo/Demo", "record": {
            "number": 42, "url": self.url, "related": related}}}}
        result = self.inspect("--related")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.server.requests, [("GET", PULL_PATH), ("POST", GRAPHQL_PATH)])
        query = self.server.query["query"]
        self.assertTrue(query.lstrip().startswith("query"))
        self.assertNotIn("mutation", query)
        self.assertIn("closingIssuesReferences", query)
        self.assertEqual(self.server.query["variables"], {"owner": "octo", "name": "demo", "number": 42, "cursor": None})
        self.assertEqual(json.loads(result.stdout)["relations"], {"kind": "closing_issues", "records": [
            {"url": issue_url, "title": "Track previews", "state": "closed", "number": 7}]})

    def test_unavailable_relations_fail_without_a_partial_report(self):
        self.server.graphql = {"data": None, "errors": [{"message": "Field unavailable"}]}
        result = self.inspect("--related")
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "")
        self.assertIn("GraphQL", result.stderr)
        self.assertEqual(self.server.requests, [("GET", PULL_PATH), ("POST", GRAPHQL_PATH)])
