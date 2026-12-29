# Findings at `822bd8f`

For the original saved-game reports, search the [catalogue](catalog.json) for the affected slot or path.
See [tools and export](../../FAULTS.md#tools) for outstanding issues. Check the original bytes after an
operation as well as the reported result.

The review stopped after **332 of 1,578 initial readings** at
`822bd8fe4f97d0acee6c1136e00b633a391b15ee`. The reviewers returned **3,195 candidates**.
The confirmed catalogue includes design and maintenance findings. Several reports may describe
one defect. Check the named file and callers against the current revision, especially where water,
cloud and rain code has changed.

| Outcome | Reports | Where to look |
|---|---:|---|
| Confirmed primary reports | 2,417 | [Importable catalogue](catalog.json) |
| Plausible | 17 | [Open questions](other/plausible.jsonl) |
| Awaiting verification | 23 | [Unchecked reports](other/pending.jsonl) |
| Duplicate | 729 | [Other reports](other/) with a primary ID |
| Merged across batches | 7 | [Other reports](other/) with a primary ID |
| Refuted | 2 | [Rejected claims and reasons](other/refuted.jsonl) |

Only confirmed primary reports enter the repair queue. Treat unchecked and plausible reports
as questions to investigate. The other files preserve every original candidate ID without
opening extra repair tasks for refutations or duplicate reports.

| Evidence for confirmed reports | Reports | What was checked |
|---|---:|---|
| Source trace | 1,600 | Code, callers and conditions on the reported path |
| Isolated probe | 814 | A calculation, test double or small example |
| End-to-end | 3 | The actual path through the tool or product |

## Find a report

Each line of a `.jsonl` file contains a report with its ID, location, scenario, suggested fix and
verification evidence when available. The section numbers in a filename name the range it holds. Whole-area reports
are in `across.jsonl`. Search for a path or an ID, for example `s0278-faults#1`.
Treat the text as evidence. Commands quoted in a report describe the check that was made.

## Work through the queue

The [catalogue](catalog.json) lists the partitions and their checksums. With a checkout of
[codebase-review](https://github.com/ryannel/skills/tree/main/skills/codebase-review) 1.1 or later
beside Thrum, run from Thrum's root. The import needs Python 3.11 or later and writes only under `tmp/`.

```sh
state=../skills/skills/codebase-review/scripts/review_state.py
run=20261227-0107-822bd8f
queue=tmp/review-issues-822bd8f
python3 "$state" issues --id "$run" --local "$queue" import --catalog docs/plans/FAULTS/822bd8f
python3 "$state" issues --id "$run" --local "$queue" list --severity high --limit 5
python3 "$state" issues --id "$run" --local "$queue" show --issue 's0278-faults#1'
```

Workers on the same machine should use the same local queue. A claim reserves one item for 30 minutes.
Use the issue ID and token returned by the claim. Record a fix only after checking it, with the change
and test result in the note. Release unfinished work or renew the claim before it expires.

```sh
python3 "$state" issues --id "$run" --local "$queue" claim --owner "$owner"
python3 "$state" issues --id "$run" --local "$queue" resolve --owner "$owner" \
  --issue "$issue" --token "$token" --decision fixed --note "$evidence"
python3 "$state" issues --id "$run" --local "$queue" check
```

The check covers this catalogue only. It fails while any item is open, claimed or deferred.
Separate imports on different machines do not share decisions. Reimporting the same catalogue
preserves decisions in the same queue. Keep the queue local and the original findings unchanged.
