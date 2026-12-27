# Findings at `822bd8f`

Start with [saved games](../../FAULTS.md#saved-games) and [export](../../FAULTS.md#tools). Both can lose
something the maker or player cannot recreate. Check the original bytes after the operation as well as
the reported result.

These are **2,352 independently confirmed reports** from a partial review of
`822bd8fe4f97d0acee6c1136e00b633a391b15ee`. They include design and maintenance findings. They are
not a count of distinct bugs in the current tree. The review sampled whole areas and read sections
closely. Further reports may share a cause. Check the named file and callers against the current
revision before taking a report on. Changes after this revision include water, cloud and rain work.

| Evidence | Reports | What was checked |
|---|---:|---|
| Source trace | 1,542 | Code, callers and conditions on the reported path |
| Isolated probe | 807 | A calculation, test double or small example |
| End-to-end | 3 | The actual path through the tool or product |

## Find a report

Each line of a `.jsonl` file is one finding with an ID, location, scenario, suggested fix and
independent check. The section numbers in a filename name the range it holds. Whole-area reports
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
