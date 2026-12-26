import ssl
import unittest
from unittest.mock import patch

from run_agent_bench import chat_completion


class BenchmarkTransport(unittest.TestCase):
    @patch("http.client.HTTPSConnection")
    @patch("http.client.HTTPConnection")
    def test_refused_before_connect(self, plain, tls):
        for endpoint, opt_in in [
            ("http://example.invalid", True),
            ("https://example.invalid", False),
            ("file:///tmp/model", True),
            ("https://dummy@example.invalid", True),
            ("https://example.invalid:bad", True),
            ("https://example.invalid/?key=dummy", True),
        ]:
            with self.subTest(endpoint=endpoint), self.assertRaises(SystemExit) as err:
                chat_completion(endpoint, "model", [], [], "dummy", allow_remote=opt_in)
            self.assertNotIn("dummy", str(err.exception))
        plain.assert_not_called()
        tls.assert_not_called()

    @patch("http.client.HTTPConnection")
    def test_loopback_without_credentials(self, plain):
        response = plain.return_value.getresponse.return_value.__enter__.return_value
        response.status = 200
        response.read.return_value = b"{}"
        for host in ["localhost", "127.0.0.1", "[::1]"]:
            chat_completion(f"http://{host}:11434/v1", "model", [], [], "dummy", allow_remote=True)
            self.assertNotIn("Authorization", plain.return_value.request.call_args.args[3])

    @patch("http.client.HTTPSConnection")
    def test_verified_remote(self, tls):
        response = tls.return_value.getresponse.return_value.__enter__.return_value
        response.status = 200
        response.read.return_value = b'{"ok":true}'
        result = chat_completion("https://example.invalid/v1", "m", [], [], "dummy", allow_remote=True)
        self.assertEqual(result, {"ok": True})
        context = tls.call_args.kwargs["context"]
        self.assertTrue(context.check_hostname)
        self.assertEqual(context.verify_mode, ssl.CERT_REQUIRED)
        self.assertEqual(tls.return_value.request.call_args.args[3]["Authorization"], "Bearer dummy")

    @patch("http.client.HTTPSConnection")
    def test_no_retry_or_error_body(self, tls):
        conn = tls.return_value
        response = conn.getresponse.return_value.__enter__.return_value
        for status in (301, 302, 303, 307, 308, 401, 500):
            response.status = status
            conn.reset_mock()
            with self.assertRaises(RuntimeError) as err:
                chat_completion("https://example.invalid", "m", [], [], "dummy", allow_remote=True)
            self.assertNotIn("dummy", str(err.exception))
            conn.request.assert_called_once()
            response.read.assert_not_called()
            conn.close.assert_called_once()
