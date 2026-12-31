import hashlib
import hmac
import unittest

import common
import events


def post(receiver, **more):
    return events.post(receiver.url, "secret", {"jobId": "j1", "ts": 1, "seq": 10, "type": "step_started", **more}, sleep=lambda s: None)


class Events(unittest.TestCase):
    def receiver(self, answer=lambda event: (200, {"ok": True})):
        receiver = common.Receiver(answer)
        self.addCleanup(receiver.close)
        return receiver

    def test_the_signature_is_over_the_bytes_sent(self):
        receiver = self.receiver()
        self.assertTrue(post(receiver))
        headers, body = receiver.raw[0]
        self.assertEqual(headers["X-Clipkit-Signature"], hmac.new(b"secret", body, hashlib.sha256).hexdigest())

    def test_cancel_in_the_answer_or_404_stops_the_job(self):
        for answer in ((200, {"ok": True, "cancel": True}), (404, {})):
            with self.assertRaises(events.Cancelled):
                post(self.receiver(lambda event, answer=answer: answer))

    def test_a_refusal_is_not_tried_again_and_a_server_error_is(self):
        refused, down = self.receiver(lambda e: (400, {})), self.receiver(lambda e: (503, {}))
        self.assertFalse(post(refused))
        self.assertFalse(post(down))
        self.assertEqual((len(refused.events), len(down.events)), (1, 5))

    def test_where_events_may_go(self):
        self.assertTrue(events.callback_allowed("https://api.example.com/x", "api.example.com"))
        for url in ("https://evil.com/x", "http://api.example.com/x", "https://a@api.example.com/x", "file:///etc/passwd"):
            self.assertFalse(events.callback_allowed(url, "api.example.com"), url)
        self.assertFalse(events.callback_allowed("https://api.example.com/x"))


if __name__ == "__main__":
    unittest.main()
