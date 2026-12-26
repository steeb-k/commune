#!/usr/bin/env bash
# Run a build again when all that stopped it was GitHub having no runner.
#
# A job waits fifteen minutes for a hosted runner and is then cancelled with
# the annotation "The job was not acquired by Runner of type hosted even after
# multiple attempts". For the Apple Silicon Mac runners that happens often:
# it stopped 1.rc10 and 1.rc11 at the arm64 half and 1.rc13 at the universal
# bundle, and each time the release sat unpublished until somebody noticed
# and pressed "Re-run failed jobs". This presses it.
#
#   bash build-aux/ci/retry-run.sh RUN_ID ATTEMPT            # decide and rerun
#   bash build-aux/ci/retry-run.sh --dry-run RUN_ID ATTEMPT  # decide and say
#
# It reruns only when **every** job of that attempt that neither succeeded nor
# was skipped carries that annotation. One job that failed for a reason of its
# own means a person has to look, and running the rest again would only bury
# the failure under a second one. A run somebody cancelled, or that a newer
# nightly cancelled, has jobs without the annotation and is left alone for
# the same reason.
#
# At most MAX_ATTEMPTS attempts in all (three unless set), so a day on which
# GitHub has no Macs at all ends in a failed run and not in a loop.
#
# Needs `gh` signed in with `actions: write` and `checks: read` on the
# repository, and GH_REPO when it is not run from a checkout.
set -euo pipefail

dry_run=false
if [ "${1:-}" = "--dry-run" ]; then
    dry_run=true
    shift
fi

run_id="${1:?usage: retry-run.sh [--dry-run] RUN_ID ATTEMPT}"
attempt="${2:?usage: retry-run.sh [--dry-run] RUN_ID ATTEMPT}"
max_attempts="${MAX_ATTEMPTS:-3}"
# How long to leave the runner pool alone before asking it again.
wait_seconds="${RETRY_WAIT_SECONDS:-300}"

no_runner='was not acquired by Runner'

say() { printf 'retry-run: %s\n' "$*"; }

if [ "$attempt" -ge "$max_attempts" ]; then
    say "attempt $attempt of run $run_id was the last of $max_attempts; not running it again"
    exit 0
fi

# Name and id of every job that did not succeed and was not skipped. A
# skipped job is one that waited on a job in this list.
stopped="$(gh api --paginate \
    "repos/{owner}/{repo}/actions/runs/$run_id/attempts/$attempt/jobs?per_page=100" \
    --jq '.jobs[] | select(.conclusion != "success" and .conclusion != "skipped") | [.id, .conclusion, .name] | @tsv')"

if [ -z "$stopped" ]; then
    say "attempt $attempt of run $run_id has no job that failed; nothing to do"
    exit 0
fi

retry=true
while IFS=$'\t' read -r job_id conclusion name; do
    if gh api "repos/{owner}/{repo}/check-runs/$job_id/annotations" --jq '.[].message' \
        | grep -q "$no_runner"; then
        say "no runner: $name"
    else
        say "$conclusion for a reason of its own: $name"
        retry=false
    fi
done <<< "$stopped"

if ! "$retry"; then
    say "leaving run $run_id alone; somebody has to look at it"
    exit 0
fi

if "$dry_run"; then
    say "would run the failed jobs of run $run_id again (dry run)"
    exit 0
fi

say "waiting $wait_seconds seconds, then running the failed jobs of run $run_id again"
sleep "$wait_seconds"
gh run rerun "$run_id" --failed
