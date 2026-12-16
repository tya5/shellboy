#!/usr/bin/env python3
"""Require test-scope timing lints and reject unapproved deadline assertions."""
import json
from pathlib import Path
from watchdog_policy import check, check_lint_scopes

root = Path(__file__).resolve().parent.parent
errors = check(root, json.loads((root / 'scripts/test-watchdog-allowances.json').read_text()))
errors.extend(check_lint_scopes(root))
if errors:
    raise SystemExit('\n'.join(errors))
print('Test watchdog policy: no unapproved real-time guards')
