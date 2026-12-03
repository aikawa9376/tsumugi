import hashlib
import hmac
import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from bot_bridge import Database, Slack, SlackThread, dispatch, post_approved


SLACK = Slack("T1", "A1", "D1", frozenset({"U1"}), "project-id", "bot-id")
NOW = 1800000000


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


if __name__ == "__main__":
    unittest.main()
