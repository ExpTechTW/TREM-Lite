#!/usr/bin/env bash
# Rejects a commit message the release notes cannot be built from.
#
# Ported from DPIP (tool/check/commits.sh). This is a gate rather than a linter
# because the message *is* the changelog: the release notes are read out of
# these bodies and published, so a commit that does not carry both languages
# leaves a hole in a note that users read. There is no second place to fix it —
# the message is immutable once pushed, and the only repair is a rebase.
# Catching it at the gate is what keeps that repair small.
#
# Usage:  tool/check/commits.sh [<range>]
#         tool/check/commits.sh origin/main..HEAD
#         tool/check/commits.sh --message <file>   # a literal message
#
# With no range it checks HEAD alone, which is what a commit-msg hook wants.
set -uo pipefail

mode=range
range="${1:-HEAD~1..HEAD}"
if [ "${1:-}" = "--message" ]; then
  mode=message
  msg_file="${2:?--message needs a file}"
fi

# Types that end up in front of a user, and therefore must be bilingual. The
# rest (chore, ci, docs, style, test, build) may be one line: nobody reads a
# release note to find out that the lockfile moved.
readonly USER_FACING='feat|fix|perf'
readonly ALL_TYPES='feat|fix|perf|refactor|docs|test|chore|build|ci|style|revert'

# A changelog entry, in one expression:  Category(locale): text
readonly LINE_RE='^(New|Optimization|Fix)\(([A-Za-z]{2,3}(-[A-Za-z0-9]+)*)\):[[:space:]]*(.+)$'

# The app's own language, and the one everyone else falls back to.
readonly REQUIRED_LOCALES='zh-Hant en-US'
readonly KNOWN_LOCALES='zh-Hant zh-Hans zh-Hant-HK en-US ja-JP ko-KR'

readonly SUMMARY_MAX=72

fail=0
note() {
  printf '  %s\n' "$1" >&2
}

count_entries() { # <entries> <category> <locale>
  local line n=0
  while IFS= read -r line; do
    [[ $line == "$2($3):"* ]] && n=$((n + 1))
  done <<<"$1"
  printf '%s' "$n"
}

check_one() { # <subject> <body> <label>
  local subject body short bad entries locales platform line loc cat base n
  subject="$1"
  body="$2"
  short="$3"
  bad=0

  # GitHub appends ` (#123)` to the summary of a merged pull request. The
  # author did not write it and cannot prevent it, so counting it against the
  # limit fails a commit that passed this very gate while the PR was open.
  subject="$(printf '%s' "$subject" | sed -E 's/ \(#[0-9]+\)$//')"

  # 1. The summary line.
  if ! grep -Eq "^($ALL_TYPES)(\([a-z0-9._-]+\))?: .+" <<<"$subject"; then
    note "summary must be '<type>(<scope>): <summary>' with type one of: ${ALL_TYPES//|/, }"
    bad=1
  fi
  if [ "${#subject}" -gt "$SUMMARY_MAX" ]; then
    note "summary is ${#subject} characters; the limit is $SUMMARY_MAX"
    bad=1
  fi
  case "$subject" in
  *.)
    note "summary must not end with a period"
    bad=1
    ;;
  esac
  # Testing for ASCII rather than for CJK ranges: one portable expression
  # instead of a `grep -P` that BSD grep does not have, and it catches kana,
  # Hangul and emoji in the same breath.
  if LC_ALL=C grep -q '[^ -~]' <<<"$subject"; then
    note "summary must be plain-ASCII English — 中文 belongs in the entry lines"
    bad=1
  fi

  # 2. Nothing that credits a tool. A commit is authored by a person; an agent
  #    that adds itself to the record makes the history lie about who is
  #    accountable for the change. Judged by *who* the trailer credits: a human
  #    Co-authored-by is how attribution survives a squash, so banning the
  #    trailer outright would destroy what it was meant to protect.
  if grep -Eqi '^(Co-authored-by|Signed-off-by):.*(claude|copilot|cursor|gpt|codex|gemini|\[bot\]|noreply@anthropic|openai)' <<<"$body"; then
    note "no tool in a Co-authored-by / Signed-off-by trailer"
    bad=1
  fi
  if grep -Eqi 'generated with|🤖|claude\.com|openai\.com' <<<"$body"; then
    note "no tool attribution in the message"
    bad=1
  fi

  # 3. Changelog lines. These are what the release notes publish, so a mistake
  #    here is a hole in something users read.
  # Matched by Bash itself: a complex pattern does not reach an external grep
  # whole on Windows. And every `grep -q` in this file reads a here-string.
  # `printf … | grep -q` cannot be trusted under `pipefail`: grep leaves at its
  # first match, printf dies writing the next line, and that failure is the
  # answer — for a message of any length, on some runs and not on others.
  entries=''
  locales=''
  while IFS= read -r line; do
    if [[ $line =~ $LINE_RE ]]; then
      entries+="${entries:+$'\n'}$line"
      loc="${BASH_REMATCH[2]}"
      case " $locales " in
      *" $loc "*) ;;
      *) locales+="${locales:+ }$loc" ;;
      esac
    elif [[ $line =~ ^(New|Optimization|Fix)[\ \(] ]]; then
      # A line that starts like an entry but does not match is the failure mode
      # worth naming: it is silently not an entry, and the only symptom is a
      # shorter published list. `en_US` for `en-US` is the one that will happen.
      note "malformed entry: $line"
      note "  expected  Category(locale): text  e.g. New(en-US): the map …"
      bad=1
    fi
  done <<<"$body"

  # Every declared locale must be one the app actually ships.
  for loc in $locales; do
    case " $KNOWN_LOCALES " in
    *" $loc "*) ;;
    *)
      note "unknown locale '$loc' — one of: ${KNOWN_LOCALES// /, }"
      bad=1
      ;;
    esac
  done

  if [ -z "$entries" ]; then
    # A user-facing type must say what to publish; nothing else has to.
    if [[ $subject =~ ^($USER_FACING)(\(|:) ]]; then
      note "a $USER_FACING commit needs at least one 'New|Optimization|Fix(<locale>): ...' line"
      bad=1
    fi
  else
    # An entry is published whatever the type of its commit, so a `chore` that
    # carries one owes both languages too.
    for loc in $REQUIRED_LOCALES; do
      case " $locales " in
      *" $loc "*) ;;
      *)
        note "missing $loc entries — every published entry needs one"
        bad=1
        ;;
      esac
    done
    # The languages are published as parallel lists, so an entry written in one
    # language and forgotten in another silently ships a shorter list to those
    # readers. An optional language may leave a whole category out; a required
    # one may not.
    for cat in New Optimization Fix; do
      base="$(count_entries "$entries" "$cat" zh-Hant)"
      for loc in $locales; do
        [ "$loc" != zh-Hant ] || continue
        n="$(count_entries "$entries" "$cat" "$loc")"
        [ "$n" -ne "$base" ] || continue
        case " $REQUIRED_LOCALES " in
        *" $loc "*) ;;
        *) [ "$n" -ne 0 ] || continue ;;
        esac
        note "$cat has $base zh-Hant entries but $n for $loc — they must pair up"
        bad=1
      done
    done
  fi

  # 4. `Platform:` is required once there are changelog entries. The release
  #    note marks every entry with its platforms, and a missing trailer used to
  #    mean "all of them" in silence — which is how desktop-only fixes shipped
  #    marked for the web as well. `all` is a decision; leaving the trailer out
  #    is not one, so it fails here, where whoever wrote the commit sees it.
  platform="$(printf '%s\n' "$body" | sed -n 's/^[Pp]latform: *//p' | head -n 1)"
  if [ -n "$entries" ] && [ -z "$platform" ]; then
    note "Platform: is required with changelog entries — all, web, desktop, macos, windows or linux"
    bad=1
  elif [ -n "$platform" ]; then
    case "$(printf '%s' "$platform" | tr '[:upper:]' '[:lower:]')" in
    all | web | desktop | macos | windows | linux) ;;
    *)
      note "Platform: must be all, web, desktop, macos, windows or linux — got '$platform'"
      bad=1
      ;;
    esac
  fi

  if [ "$bad" -ne 0 ]; then
    printf '\n✗ %s  %s\n' "$short" "$subject" >&2
    fail=1
  fi
}

if [ "$mode" = message ]; then
  check_one "$(head -n 1 "$msg_file")" "$(tail -n +2 "$msg_file")" "draft"
else
  commits="$(git rev-list --no-merges "$range" 2>/dev/null || true)"
  if [ -z "$commits" ]; then
    echo "commit gate: no commits in $range"
    exit 0
  fi
  for sha in $commits; do
    check_one "$(git log -1 --format=%s "$sha")" \
      "$(git log -1 --format=%b "$sha")" "$(git log -1 --format=%h "$sha")"
  done
fi

if [ "$fail" -ne 0 ]; then
  cat >&2 <<'EOF'

A commit message cannot be edited after the fact, so this has to be fixed by
rewriting the commits and force-pushing the branch:

    git rebase -i <base>          # mark the offenders as `reword`
    git push --force-with-lease

`--force-with-lease` rather than `--force`: it refuses if someone else has
pushed in the meantime, which is the case where a plain force-push silently
destroys their work.

The format is in commit.md.
EOF
  exit 1
fi

if [ "$mode" = message ]; then
  echo "commit gate: the draft message is OK"
else
  echo "commit gate: $(printf '%s\n' "$commits" | wc -l | tr -d ' ') commit(s) OK"
fi
