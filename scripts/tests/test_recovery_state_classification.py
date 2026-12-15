"""Classify lifecycle values declared by schema CHECK constraints.

Coverage does not extend to unconstrained state/status domains: tool groups,
calls and results; delivery and attachment sends; drafts, replacements and
operation receipts; index spaces, embedding and GC jobs; provider output
status; and shell stdin state. Some have recovery owners, but no exhaustive
stored-value domain is verified here.
"""

import re
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from schema_files import current_sql


class RecoveryStateClassification(unittest.TestCase):
    def test_schema_lifecycle_states_have_an_owner_or_need_no_recovery(self):
        # The schema is the only source of admitted enum values. This table is
        # the design decision for each value, not an alternate admission list.
        classification = {
            ('run', 'state'): {'interrupt_previous_work': 'live stopping', None: 'completed stopped failed'},
            ('turn', 'state'): {'interrupt_previous_work / usage_limit_retry': 'preparing running waiting recovery_wait', None: 'completed stopped failed'},
            ('model_attempt', 'state'): {'interrupt_previous_attempts': 'preparing inflight', None: 'completed failed incomplete cancelled'},
            ('shell_execution', 'state'): {'interrupt_previous_work / retire_oneshot': 'starting running stopping', None: 'exited failed stopped'},
            ('receipt', 'state'): {'message_delivery / revisit': 'accepted held', None: 'applied cancelled'},
            ('attachment_delivery', 'status'): {'interrupt_previous_work / attachment_delivery': 'accepted held', None: 'applied cancelled'},
            ('attachment_selection', 'state'): {None: 'active excluded'},
            ('managed_file', 'state'): {'managed-file reconciliation': 'creating deleting', None: 'ready deleted failed'},
        }
        schema = current_sql()
        checked = set()
        for table, ddl in re.findall(r'CREATE TABLE\s+(?:IF NOT EXISTS\s+)?"?(\w+)"?\s*\((.*?);', schema, re.I | re.S):
            for column, states in re.findall(r'\bCHECK\s*\(\s*"?(state|status)"?\s+IN\s*\(([^)]+)\)', ddl, re.I):
                key = (table.lower(), column.lower())
                with self.subTest(column=key):
                    self.assertIn(key, classification)
                    admitted = [token.strip()[1:-1] for token in states.split(',')]
                    classified = [state for group in classification[key].values() for state in group.split()]
                    self.assertCountEqual(admitted, classified)
                checked.add(key)
        self.assertEqual(checked, classification.keys())
