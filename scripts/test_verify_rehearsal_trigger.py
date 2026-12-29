#!/usr/bin/env python3
"""Offline fixtures for the historical push guard; no GitHub writes."""
import unittest
from copy import deepcopy
from verify_rehearsal_trigger import (
    BEFORE, EXPECTED_OUTPUT, MARKER_TEXT, OLD_PIN, REF, REPOSITORY,
    verify_after, verify_before,
)

class RehearsalGuard(unittest.TestCase):
    def setUp(self):
        self.sha = "1" * 40
        self.event = dict(ref=REF, before=BEFORE, after=self.sha,
                          repository={"full_name": REPOSITORY}, forced=False,
                          created=False, deleted=False)
        self.env = dict(GITHUB_SHA=self.sha, GITHUB_EVENT_NAME="push",
                        GITHUB_REPOSITORY=REPOSITORY, GITHUB_REF=REF)

    def test_exact_event_and_actual_pin(self):
        verify_before(self.event, self.env, OLD_PIN, MARKER_TEXT)
        verify_after(EXPECTED_OUTPUT)

    def test_wrong_or_repeated_event_fails(self):
        for field, value in [("before", "2"*40), ("after", "2"*40),
                             ("forced", True), ("created", True), ("deleted", True),
                             ("ref", "refs/heads/main"), ("repository", {"full_name":"wrong/repo"})]:
            with self.subTest(field=field):
                event = deepcopy(self.event)
                event[field] = value
                with self.assertRaises(ValueError):
                    verify_before(event, self.env, OLD_PIN, MARKER_TEXT)

    def test_wrong_context_and_pin_marker_fail(self):
        for field, value in [("GITHUB_EVENT_NAME", "workflow_dispatch"),
                             ("GITHUB_REF", "refs/heads/main"),
                             ("GITHUB_REPOSITORY", "wrong/repo"),
                             ("GITHUB_SHA", BEFORE)]:
            with self.subTest(field=field):
                env = self.env.copy()
                env[field] = value
                with self.assertRaises(ValueError):
                    verify_before(self.event, env, OLD_PIN, MARKER_TEXT)
        with self.assertRaises(ValueError):
            verify_before(self.event, self.env, dict(OLD_PIN, version="1.8.73"), MARKER_TEXT)
        with self.assertRaises(ValueError):
            verify_before(self.event, self.env, OLD_PIN, MARKER_TEXT + "again")

    def test_discovery_drift_or_duplicate_output_fails(self):
        for output in [EXPECTED_OUTPUT.replace("1.8.73", "1.8.74"),
                       EXPECTED_OUTPUT.replace("changed=true", "changed=false"),
                       EXPECTED_OUTPUT.replace("61f2c63", "61f2c64"),
                       EXPECTED_OUTPUT + "changed=true\n"]:
            with self.subTest(output=output):
                with self.assertRaises(ValueError):
                    verify_after(output)

if __name__ == "__main__":
    unittest.main()
