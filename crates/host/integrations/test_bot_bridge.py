from dataclasses import replace
import hashlib
import hmac
import io
import json
import os
import sqlite3
import subprocess
import tempfile
import threading
import unittest
from pathlib import Path
from unittest.mock import patch

from bot_bridge import Database, GitHub, Slack, SlackThread, consume_jobs, dispatch, post_approved, send_ready_replies


SLACK = Slack("T1", "A1", "D1", frozenset({"U1"}), "project-id", "bot-id")
NOW = 1800000000
GITHUB = GitHub(123, "test/repo", frozenset({456}), "github-project", "reviewer")


def slack_event(**changes):
    event = {
        "type": "message", "channel_type": "im", "channel": "D1", "user": "U1",
        "ts": "1800000000.000002", "thread_ts": "1800000000.000001", "text": "Hello",
    }
    event.update(changes)
    return {
        "type": "event_callback", "team_id": "T1", "api_app_id": "A1",
        "event_id": "Ev123", "event": event,
    }


def signed_slack(body, at=NOW):
    signature = hmac.new(b"test-key", f"v0:{at}:".encode() + body, hashlib.sha256)
    return {"X-Slack-Request-Timestamp": str(at), "X-Slack-Signature": "v0=" + signature.hexdigest()}


def github_event(**changes):
    event = {
        "action": "submitted",
        "repository": {"id": 123, "full_name": "test/repo"},
        "pull_request": {"user": {"id": 456}, "number": 12, "title": "untrusted title"},
        "review": {"id": 789, "state": "changes_requested", "body": "untrusted review"},
    }
    event.update(changes)
    return json.dumps(event).encode()


def signed_github(body, delivery="slot-one", event="pull_request_review"):
    signature = hmac.new(b"github-secret", body, hashlib.sha256)
    return {
        "X-Hub-Signature-256": "sha256=" + signature.hexdigest(),
        "X-GitHub-Event": event,
        "X-GitHub-Delivery": delivery,
    }


class BotBridgeTest(unittest.TestCase):
    def test_slack_accepts_signed_messages_from_the_bound_app_workspace_dm_and_user(self):
        body = json.dumps(slack_event()).encode()
        job = SLACK.receive(signed_slack(body), body, "test-key", NOW)
        self.assertEqual((job.project, job.bot), ("project-id", "bot-id"))
        self.assertEqual(job.thread, SlackThread("T1", "A1", "D1", "U1", "1800000000.000001"))
        self.assertIsNone(SLACK.receive(signed_slack(body), body + b" ", "test-key", NOW))
        self.assertIsNone(SLACK.receive(signed_slack(body, NOW - 301), body, "test-key", NOW))
        for event in (
            dict(slack_event(), team_id="T2"),
            dict(slack_event(), api_app_id="A2"),
            slack_event(user="U2"),
            slack_event(channel="D2"),
            slack_event(channel_type="channel"),
            slack_event(subtype="message_changed"),
            slack_event(bot_id="B1"),
            slack_event(text="hi\x1b[201~"),
        ):
            with self.subTest(event=event):
                body = json.dumps(event).encode()
                self.assertIsNone(SLACK.receive(signed_slack(body), body, "test-key", NOW))

    def test_queued_events_survive_restart_and_claimed_events_are_never_replayed(self):
        with tempfile.TemporaryDirectory() as path:
            file = Path(path) / "events.sqlite3"
            database = Database(file)
            body = json.dumps(slack_event()).encode()
            job = SLACK.receive(signed_slack(body), body, "test-key", NOW)
            self.assertTrue(database.enqueue(job))
            self.assertFalse(database.enqueue(job))
            database = Database(file)
            self.assertEqual(database.claim(), job)
            database = Database(file)
            self.assertIsNone(database.claim())
            self.assertFalse(database.enqueue(job))
            self.assertEqual(database.pending()[0]["status"], "dispatching")

    def test_the_bridge_recovers_from_claim_and_completion_write_errors_without_repeating_delivery(self):
        with tempfile.TemporaryDirectory() as path:
            database = Database(Path(path) / "events.sqlite3")
            body = github_event()
            first = GITHUB.receive(signed_github(body), body, "github-secret")
            body = github_event(review={"id": 790, "state": "approved"})
            second = GITHUB.receive(signed_github(body), body, "github-secret")
            database.enqueue(first)
            database.enqueue(second)
            stop = threading.Event()
            claim = database.claim
            finish = database.finish

            def next_job():
                job = claim()
                if job is None:
                    stop.set()
                return job

            claim_attempts = iter([False, True])
            finish_attempts = iter([False, True])

            def recoverable_claim():
                if not next(claim_attempts, True):
                    raise sqlite3.OperationalError("database is locked")
                return next_job()

            def recoverable_finish(event, result):
                if not next(finish_attempts, True):
                    raise sqlite3.OperationalError("database is locked")
                finish(event, result)

            result = {"session": "abc", "code": "abcd", "reference": "reference"}
            with (patch.object(database, "claim", side_effect=recoverable_claim),
                  patch.object(database, "finish", side_effect=recoverable_finish),
                  patch.object(stop, "wait", side_effect=lambda _: stop.is_set()),
                  patch("bot_bridge.sys.stderr", new=io.StringIO()),
                  patch("bot_bridge.run_tsumugi", return_value=result) as run):
                consume_jobs(stop, database, "tsumugi", None, None, GITHUB)
            self.assertEqual([call.args[2] for call in run.call_args_list], [first, second])
            self.assertEqual(database.sent(first.id)[1], result)
            self.assertEqual(database.sent(second.id)[1], result)

    def test_an_approved_reply_goes_only_to_the_original_authorized_slack_thread(self):
        with tempfile.TemporaryDirectory() as path:
            database = Database(Path(path) / "events.sqlite3")
            body = json.dumps(slack_event()).encode()
            job = SLACK.receive(signed_slack(body), body, "test-key", NOW)
            database.enqueue(job)
            database.claim()
            database.finish(job.id, {"session": "abc", "code": "abcd", "reference": "123"})
            other_bot = Slack("T1", "A1", "D1", frozenset({"U1"}), "project-id", "other-bot")
            with patch("bot_bridge.post_slack") as post:
                with self.assertRaises(ValueError):
                    post_approved(database, other_bot, job.id, "approved", "token")
                post.assert_not_called()
                post_approved(database, SLACK, job.id, "approved", "token")
                post.assert_called_once_with("token", job.thread, "approved")
                with self.assertRaises(ValueError):
                    post_approved(database, SLACK, job.id, "approved", "token")

    def test_slack_dispatch_uses_the_local_bot_entry_and_sends_only_a_fixed_receipt(self):
        with tempfile.TemporaryDirectory() as path:
            database = Database(Path(path) / "events.sqlite3")
            body = json.dumps(slack_event(text="Private request")).encode()
            job = SLACK.receive(signed_slack(body), body, "test-key", NOW)
            database.enqueue(job)
            delivery = {"session": "abc", "code": "abcd", "reference": "123"}
            stdout = json.dumps({"ok": True, "result": delivery})
            with (patch.dict(os.environ, {"TSUMUGI_SLACK_SIGNING_SECRET": "test-key",
                                          "TSUMUGI_SLACK_BOT_TOKEN": "token"}),
                  patch("bot_bridge.subprocess.run", return_value=subprocess.CompletedProcess(
                      [], 0, stdout=stdout)) as run,
                  patch("bot_bridge.post_slack") as post):
                dispatch(database, database.claim(), "tsumugi", SLACK, "token")
            self.assertEqual(run.call_args.args[0], [
                "tsumugi", "bot", "prompt", "bot-id", "--project", "project-id", "--json",
            ])
            self.assertIn("Private request", run.call_args.kwargs["input"])
            self.assertFalse(any(key.startswith("TSUMUGI_SLACK_") for key in run.call_args.kwargs["env"]))
            post.assert_called_once_with(
                "token", job.thread, "Tsumugi delivered your message. A reviewed reply can be posted here.",
            )
            self.assertEqual(database.sent(job.id)[1], delivery)

    def test_an_opted_in_slack_answer_reaches_the_initiating_thread_without_local_approval_after_restart(self):
        slack = replace(SLACK, automatic_replies=True)
        with tempfile.TemporaryDirectory() as path:
            file = Path(path) / "events.sqlite3"
            database = Database(file)
            body = json.dumps(slack_event()).encode()
            job = slack.receive(signed_slack(body), body, "test-key", NOW)
            database.enqueue(job)
            delivery = {"session": "abc", "code": "abcd", "reference": "reference"}
            with (patch("bot_bridge.time.time", return_value=NOW),
                  patch("bot_bridge.run_tsumugi", side_effect=[
                      delivery, {"text": None}, {"text": "The build finished."},
                  ]) as run,
                  patch("bot_bridge.post_slack") as post):
                dispatch(database, database.claim(), "tsumugi", slack, "token")
                run.assert_called_once_with("tsumugi", "prompt", job, "--slack-reply", text=job.text)
                database = Database(file)
                send_ready_replies(database, "tsumugi", slack, "token")
                self.assertEqual(post.call_count, 1)
                send_ready_replies(database, "tsumugi", slack, "token")
                send_ready_replies(Database(file), "tsumugi", slack, "token")
                run.assert_called_with("tsumugi", "reply-draft", job, "--session", "abc",
                                       "--reference", "reference", "--slack-reply")
                self.assertEqual(run.call_count, 3)
                self.assertEqual(post.call_count, 2)
                post.assert_called_with("token", job.thread, "The build finished.")
            self.assertEqual(database.pending(), [])

    def test_automatic_replies_respect_the_current_binding_and_original_opt_in(self):
        slack = replace(SLACK, automatic_replies=True)
        with tempfile.TemporaryDirectory() as path:
            database = Database(Path(path) / "events.sqlite3")
            manual = json.dumps(slack_event()).encode()
            automatic = json.dumps(dict(slack_event(), event_id="Ev456")).encode()
            database.enqueue(SLACK.receive(signed_slack(manual), manual, "test-key", NOW))
            database.enqueue(slack.receive(signed_slack(automatic), automatic, "test-key", NOW))
            delivery = {"session": "abc", "code": "abcd", "reference": "reference"}
            with (patch("bot_bridge.time.time", return_value=NOW),
                  patch("bot_bridge.run_tsumugi", return_value=delivery) as run,
                  patch("bot_bridge.post_slack") as post):
                dispatch(database, database.claim(), "tsumugi", slack, "token")
                self.assertNotIn("--slack-reply", run.call_args.args)
                dispatch(database, database.claim(), "tsumugi", slack, "token")
                run.reset_mock()
                post.reset_mock()
                send_ready_replies(database, "tsumugi", SLACK, "token")
                send_ready_replies(database, "tsumugi", replace(slack, users=frozenset({"U2"})), "token")
                run.assert_not_called()
                post.assert_not_called()
                run.return_value = {"text": "A reply for the opted-in event"}
                send_ready_replies(database, "tsumugi", slack, "token")
                run.assert_called_once()
                self.assertEqual(run.call_args.args[2].id, "slack/Ev456")

    def test_github_routes_signed_submitted_reviews_for_the_bound_repository_and_pull_request_author(self):
        body = github_event()
        job = GITHUB.receive(signed_github(body), body, "github-secret")
        self.assertEqual((job.project, job.bot), ("github-project", "reviewer"))
        self.assertIn("https://github.com/test/repo/pull/12#pullrequestreview-789", job.text)
        self.assertIn("changes_requested", job.text)
        self.assertNotIn("untrusted title", job.text)
        self.assertNotIn("untrusted review", job.text)
        self.assertIsNone(GITHUB.receive(signed_github(body), body + b" ", "github-secret"))
        self.assertIsNone(GITHUB.receive(
            signed_github(body, event="pull_request_review_comment"), body, "github-secret"))
        for body in (
            github_event(action="edited"),
            github_event(repository={"id": 321, "full_name": "test/repo"}),
            github_event(repository={"id": 123, "full_name": "other/repo"}),
            github_event(pull_request={"user": {"id": 457}, "number": 12}),
            github_event(pull_request={"user": [], "number": 12}),
            github_event(review={"id": 789, "state": "pending"}),
        ):
            with self.subTest(body=body):
                self.assertIsNone(GITHUB.receive(signed_github(body), body, "github-secret"))

    def test_redeliveries_with_new_delivery_ids_still_name_the_same_review_across_restarts(self):
        with tempfile.TemporaryDirectory() as path:
            file = Path(path) / "events.sqlite3"
            body = github_event()
            first = GITHUB.receive(signed_github(body), body, "github-secret")
            self.assertTrue(Database(file).enqueue(first))
            self.assertEqual(Database(file).claim(), first)
            second = GITHUB.receive(signed_github(body, delivery="slot-two"), body, "github-secret")
            database = Database(file)
            self.assertFalse(database.enqueue(second))
            self.assertIsNone(database.claim())
            another = github_event(review={"id": 790, "state": "approved"})
            self.assertTrue(database.enqueue(GITHUB.receive(signed_github(another), another, "github-secret")))

    def test_a_github_review_uses_the_ordinary_bot_entry_without_posting_to_slack_or_passing_credentials(self):
        with tempfile.TemporaryDirectory() as path:
            database = Database(Path(path) / "events.sqlite3")
            body = github_event()
            job = GITHUB.receive(signed_github(body), body, "github-secret")
            database.enqueue(job)
            stdout = json.dumps({"ok": True, "result": {"session": "abc", "code": "abcd", "reference": "123"}})
            with (patch.dict(os.environ, {"TSUMUGI_GITHUB_WEBHOOK_SECRET": "github-secret"}),
                  patch("bot_bridge.subprocess.run", return_value=subprocess.CompletedProcess(
                      [], 0, stdout=stdout)) as run,
                  patch("bot_bridge.post_slack") as post):
                dispatch(database, database.claim(), "tsumugi", SLACK, "token", GITHUB)
            self.assertEqual(run.call_args_list[0].args[0], [
                "tsumugi", "bot", "refresh-pull-request", "reviewer", "--project",
                "github-project", "--json", "--url", "https://github.com/test/repo/pull/12",
            ])
            self.assertIsNone(run.call_args_list[0].kwargs["input"])
            self.assertEqual(run.call_args.args[0], [
                "tsumugi", "bot", "prompt", "reviewer", "--project", "github-project", "--json",
            ])
            self.assertNotIn("TSUMUGI_GITHUB_WEBHOOK_SECRET", run.call_args.kwargs["env"])
            self.assertEqual(database.pending()[0]["status"], "sent")
            post.assert_not_called()


if __name__ == "__main__":
    unittest.main()
