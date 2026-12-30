"""Exercise game selection and digest rejection through the match command."""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch


SCRIPT = Path(__file__).with_name("session_match.py")
CHILD_SHIM = Path(__file__).with_name("child_fixture_exec.sh").resolve()


class LeasedMatch(unittest.TestCase):
    def test_a_failed_host_launch_closes_the_match_without_another_display_process(self):
        # The transport launcher looks up rustc on import. This case starts no peers.
        with patch.dict(sys.modules, transport_link=object()):
            import session_windowed

        with (
            patch.object(session_windowed.conformance, "identity", return_value={}),
            patch.object(session_windowed, "WindowMatch") as match,
            patch.object(session_windowed, "subprocess") as processes,
        ):
            match.return_value.launch_host.side_effect = RuntimeError("no host")
            prepared = (Path("stage"), Path("unused"), {}, {})
            with self.assertRaisesRegex(RuntimeError, "no host"):
                session_windowed.proof("mac-metal", None, None, False, prepared)
            match.return_value.close.assert_called_once_with()
            processes.run.assert_not_called()
            processes.Popen.assert_not_called()


@unittest.skipUnless(os.name == "posix", "the Mac program fixture uses an executable script")
class GameSelection(unittest.TestCase):
    def test_selects_the_requested_program_and_rejects_a_divergent_replica(self):
        with tempfile.TemporaryDirectory() as scratch:
            directory = Path(scratch)
            program = directory / "game-match"
            body = directory / "game-match.body"
            output = directory / "proof.json"
            program.symlink_to(CHILD_SHIM)
            body.write_text("""#!/usr/bin/env python3
import json
import sys
assert sys.argv[1:] == ["memory", "harsh", "2"]
world = {"tick": 2, "rule_set": "fe" * 32, "digests": [[1, "first"], [2, "second"]]}
print(json.dumps({"digest_interval": 1, "host": world, "players": [world]}))
""")
            command = [sys.executable, SCRIPT, "memory", "game", "--program", program,
                       "--profile", "harsh", "--ticks", "2", "--output", output]
            env = dict(os.environ, THRUM_CHILD_SHIM_BODY=str(body))
            subprocess.run(command, check=True, capture_output=True, text=True, env=env)
            proof = json.loads(output.read_text())
            self.assertEqual(proof["match"]["host"]["rule_set"], "fe" * 32)
            self.assertEqual(proof["program"], str(program.resolve()))

            output.unlink()
            body.write_text(body.read_text().replace(
                "[world]", "[dict(world, digests=[[1, 'first'], [2, 'different']])]"))
            rejected = subprocess.run(command, capture_output=True, text=True, env=env)
            self.assertNotEqual(rejected.returncode, 0)
            self.assertIn("replica did not match the host", rejected.stderr)
            self.assertFalse(output.exists())


if __name__ == "__main__":
    unittest.main()
