"""Compare Pancake wallet delivery with Core receipts. Prints counts only."""

import argparse
from collections import Counter
import json
import os
import re
import subprocess
import sys

INBOX = """
SELECT state, channel_id, encode(sha256(payload), 'hex')
FROM public.payment_pancake_wallet_inbox
"""
RECEIPTS = """
SELECT CASE WHEN e.receipt_id IS NOT NULL AND r.id IS NOT NULL
                 AND e.payload_hash = p.payload_hash THEN 'accepted' ELSE 'incomplete' END,
       p.channel_id, encode(sha256(p.signed_payload), 'hex')
FROM core_payments.accepted_proofs p
JOIN core_payments.intents i ON i.id=p.intent_id AND i.channel_id=p.channel_id
LEFT JOIN core_payments.provider_events e
       ON (e.event_id,e.intent_id,e.channel_id)=(p.event_id,p.intent_id,p.channel_id)
LEFT JOIN core_payments.receipts r ON r.id=e.receipt_id AND r.intent_id=e.intent_id
WHERE i.provider='waffo_pancake'
"""


def snapshot(database, query):
    if not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]{0,62}", database):
        raise ValueError("expected a database name")
    env = dict(
        os.environ, PGOPTIONS="-c default_transaction_read_only=on -c statement_timeout=60000"
    )
    result = subprocess.run(
        ["psql", "-XqAtw", "-v", "ON_ERROR_STOP=1", "-d", database],
        input="BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY;\n" + query + ";\nROLLBACK;\n",
        text=True,
        capture_output=True,
        check=True,
        timeout=75,
        env=env,
    )
    rows = Counter()
    for line in result.stdout.splitlines():
        status, channel, digest = line.split("|")
        if (
            status not in {"accepted", "rejected", "pending", "incomplete"}
            or not re.fullmatch("[0-9a-f]{64}", digest)
            or not channel.isdigit()
        ):
            raise ValueError("invalid result")
        rows[status, channel, digest] += 1
    return rows


def compare(inbox, proofs):
    def accepted(rows):
        return Counter({(c, h): n for (s, c, h), n in rows.items() if s == "accepted"})

    left, right = accepted(inbox), accepted(proofs)
    return {
        "matched": sum((left & right).values()),
        "inbox_only": sum((left - right).values()),
        "core_only": sum((right - left).values()),
        "pending": sum(n for (s, _, _), n in inbox.items() if s == "pending"),
        "rejected": sum(n for (s, _, _), n in inbox.items() if s == "rejected"),
        "incomplete": sum(proofs.values()) - sum(right.values()),
        "duplicate_inbox_payloads": sum(left.values()) - len(left),
        "duplicate_core_payloads": sum(right.values()) - len(right),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--payments", required=True)
    parser.add_argument("--core", required=True)
    args = parser.parse_args()
    for _ in range(3):
        before = snapshot(args.payments, INBOX)
        proofs = snapshot(args.core, RECEIPTS)
        after = snapshot(args.payments, INBOX)
        if before == after:
            report = compare(before, proofs)
            print(json.dumps(report, sort_keys=True))
            return int(any(v for k, v in report.items() if k not in {"matched", "rejected"}))
    raise ValueError("busy inbox")


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (ValueError, OSError, subprocess.SubprocessError):
        print(
            "Audit unavailable. Check read access, database names and inbox activity.",
            file=sys.stderr,
        )
        sys.exit(2)
