"""Run the selected architecture suites in one interpreter, keeping each module's fixtures."""

import sys
import unittest

from shape_fixtures import fixtures


def run(name):
    print(f"==> guard suite {name}", file=sys.stderr)
    cases = unittest.TestLoader().discover("scripts", pattern=name)
    return cases.countTestCases() > 0 and unittest.TextTestRunner().run(cases).wasSuccessful()


if __name__ == "__main__":
    if not sys.argv[1:]:
        raise SystemExit("Pass the guard test modules to run.")
    with fixtures():
        failed = [name for name in sys.argv[1:] if not run(name)]
    if failed:
        raise SystemExit("Failed suites include " + ", ".join(failed))
