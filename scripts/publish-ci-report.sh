# Sourced by the jobs that publish generated data to main.
ci_report_files=(
  README.md PERFORMANCE.md SUPPORT.md CRATES_SUPPORT.md TODO.md
  bench/kpi_ratchet.txt bench/rustc_ratio.txt site/compare/data/rustc_ratio.json
  cratebench/survey/history.tsv cratebench/survey/passing.txt cratebench/survey/results.json
)

same_crate_inputs() {
  git diff --quiet "$1" "$2" -- . "${ci_report_files[@]/#/:(exclude,literal)}"
}

publish_ci_report() (
  if [[ "$GITHUB_REF" != refs/heads/main ]] || ! same_crate_inputs HEAD^ HEAD; then
    echo "::error::Only generated report updates can use the report publication check."
    return 1
  fi

  if ! git diff --quiet HEAD^ HEAD -- cratebench/survey/passing.txt; then
    baseline=$(mktemp) || return 1
    git show HEAD^:cratebench/survey/passing.txt > "$baseline" &&
      python3 cratebench/survey/ratchet.py tighten "$baseline" cratebench/survey/results.json &&
      cmp "$baseline" cratebench/survey/passing.txt &&
      python3 cratebench/survey/ratchet.py check "$baseline" cratebench/survey/results.json
    verified=$?
    rm -f "$baseline"
    if (( verified != 0 )); then
      echo "::error::The generated baseline must retain its entries and its tier, and add only what the results let tightening add."
      return 1
    fi
  fi

  # GitHub needs the commit object before it can attach a status. Publish the same SHA
  # to main by fast-forward so a concurrent merge forces the publisher to retry.
  sha=$(git rev-parse HEAD) || return 1
  staging="refs/heads/ci-report/${GITHUB_RUN_ID}-${GITHUB_RUN_ATTEMPT}-${GITHUB_JOB}-${sha}"
  git push -q origin "$sha:$staging" || return 1
  trap 'git push -q --force-with-lease="$staging:$sha" origin ":$staging" || echo "::warning::Could not remove $staging"' EXIT
  gh api --method POST "repos/$GITHUB_REPOSITORY/statuses/$sha" \
    -f context='Crate support ratchet' -f state=success \
    -f description='Generated report with verified crate survey inputs' \
    -f target_url="$GITHUB_SERVER_URL/$GITHUB_REPOSITORY/actions/runs/$GITHUB_RUN_ID" > /dev/null || return 1
  git push -q origin "$sha:refs/heads/main"
)
