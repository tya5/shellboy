import re
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[2]


class RecoveryStateClassification(unittest.TestCase):
    def test_schema_lifecycle_states_have_an_owner_or_need_no_recovery(self):
        # This table classifies states; derive admitted values from existing
        # schema constraints or the recovery validator, never writer literals.
        classification = {
            ('run', 'state'): {'interrupt_previous_work': 'live stopping', None: 'completed stopped failed'},
            ('turn', 'state'): {'interrupt_previous_work / usage_limit_retry': 'preparing running waiting recovery_wait', None: 'completed stopped failed'},
            ('model_attempt', 'state'): {'interrupt_previous_attempts': 'preparing inflight', None: 'completed failed incomplete cancelled'},
            ('shell_execution', 'state'): {'interrupt_previous_work / retire_oneshot': 'starting running stopping', None: 'exited failed stopped'},
            ('receipt', 'state'): {'message_delivery / revisit': 'accepted held', None: 'applied cancelled'},
            ('attachment_delivery', 'status'): {'interrupt_previous_work / attachment_delivery': 'accepted held', None: 'applied cancelled'},
            ('attachment_selection', 'state'): {None: 'active excluded'},
            ('tool_group', 'state'): {'repair_interrupted_tool_groups': 'running completed'},
            ('tool_call', 'state'): {'repair_interrupted_tool_groups': 'pending running completed'},
            ('managed_file', 'state'): {'managed-file reconciliation': 'creating deleting', None: 'ready deleted failed'},
        }
        schema = (ROOT / 'src/storage/current.sql').read_text()
        domains = {}
        lifecycle_columns = set()
        for table, ddl in re.findall(r'CREATE TABLE\s+(?:IF NOT EXISTS\s+)?"?(\w+)"?\s*\((.*?);', schema, re.I | re.S):
            for column in re.findall(r'(?:^|,)\s*"?(state|status|stdin_state)"?\s+\w+', ddl, re.I):
                lifecycle_columns.add((table.lower(), column.lower()))
            for column, states in re.findall(r'\bCHECK\s*\(\s*"?(state|status|stdin_state)"?\s+IN\s*\(([^)]+)\)', ddl, re.I):
                domains[(table.lower(), column.lower())] = re.findall(r"'([^']+)'", states)
        # These columns have no closed schema domain. A repair validator is
        # authoritative for the states it accepts when a group is visited;
        # it is not a constraint on every stored row. Completed groups and
        # calls can still need work when a call or result is unresolved.
        repair = (ROOT / 'src/control/state/interrupted_tools.rs').read_text()
        for table, kind in [('tool_group', 'Group'), ('tool_call', 'Call')]:
            matcher, = re.findall(
                r'if !matches!\(state\.as_str\(\), ((?:"[^"]+"(?:\s*\|\s*)?)+)\)'
                r'\s*\{\s*return Err\(RepairError::Structural\(ToolRepairReason::Unknown'
                + kind + r'State\)\);', repair,
            )
            key = (table, 'state')
            self.assertNotIn(key, domains)
            domains[key] = re.findall(r'"([^"]+)"', matcher)

        # Explicit coverage gaps, not claims that these domains are terminal
        # or that their values are exhaustively known. Name their consumers
        # so an added column cannot silently disappear from this gate.
        without_closed_domain = {
            ('attachment_send', 'state'): 'attachment attempt bookkeeping',
            ('delivery', 'state'): 'message delivery and repair',
            ('draft', 'state'): 'draft submission and replay',
            ('embedding_job', 'state'): 'index bootstrap recovery and queue',
            ('gc_job', 'state'): 'GC resumption',
            ('index_space', 'state'): 'index lifecycle and reclamation',
            ('operation_receipt', 'state'): 'operation replay and receipt retention',
            ('output_item', 'status'): 'provider output evidence',
            ('replacement', 'state'): 'history replacement and pruning',
            ('shell_execution', 'stdin_state'): 'shell stdin bookkeeping',
            ('tool_result', 'status'): 'tool result evidence, including repair results',
        }
        self.assertEqual(lifecycle_columns - domains.keys(), without_closed_domain.keys())
        self.assertEqual(domains.keys(), classification.keys())
        for key, admitted in domains.items():
            with self.subTest(column=key):
                classified = [state for group in classification[key].values() for state in group.split()]
                self.assertCountEqual(admitted, classified)
