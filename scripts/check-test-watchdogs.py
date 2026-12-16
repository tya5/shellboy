#!/usr/bin/env python3
"""Require test-scope timing lints and reject unapproved deadline assertions."""
from pathlib import Path
from watchdog_policy import TestInventory, check_watchdog_policy

root = Path(__file__).resolve().parent.parent
inventory = TestInventory(root)
errors = check_watchdog_policy(inventory)
if errors:
    raise SystemExit('\n'.join(errors))
print('Test watchdog policy: no unapproved real-time guards')
