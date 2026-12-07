#!/usr/bin/env bash
#
# Copyright 2026 IOG.
#
# Licensed under the Apache License, Version 2.0 (the "License");
# you may not use this file except in compliance with the License.
# You may obtain a copy of the License at
#
#     http://www.apache.org/licenses/LICENSE-2.0
#
# Unless required by applicable law or agreed to in writing, software
# distributed under the License is distributed on an "AS IS" BASIS,
# WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
# See the License for the specific language governing permissions and
# limitations under the License.

# Refuses any deployment other than account_custody alone.
#
# Usage: scripts/deploy-check.sh [ANCHOR_ARGS...]
#
# Anchor.toml runs it as the pre-deploy hook, with no arguments: it then
# checks the command line of the anchor process that runs it, which must
# be `anchor deploy`, so `anchor test` never deploys. Given arguments, it
# checks them as the arguments of `anchor deploy` or
# `anchor program deploy`. It passes only when the command names
# account_custody, as the value of -p or --program-name or as the path of
# account_custody.so, and names neither test_dex nor test_hook. The test
# programs exist for the tests and are never deployed.

set -euo pipefail

readonly PROGRAM="account_custody"

# Prints the command line of the closest anchor process above this one.
anchor_command() {
  local pid=$PPID
  local args
  while [ "$pid" -gt 1 ]; do
    args=$(ps -ww -o args= -p "$pid")
    case "$(basename -- "${args%% *}")" in
      anchor | anchor-*)
        echo "$args"
        return
        ;;
    esac
    pid=$(ps -o ppid= -p "$pid" | tr -d ' ')
  done
}

# Exits with an error naming the refused command.
refuse() {
  echo "deploy-check: refused \`anchor $*\`: deploy $PROGRAM alone, with scripts/deploy.sh or anchor deploy -p $PROGRAM" >&2
  exit 1
}

# Prints the subcommand words of the anchor arguments, skipping options.
subcommand() {
  local previous=""
  for arg in "$@"; do
    case "$previous" in
      --provider.cluster | --provider.wallet | --commitment) ;;
      *)
        case "$arg" in
          -*) ;;
          *) printf '%s ' "$arg" ;;
        esac
        ;;
    esac
    previous=$arg
  done
}

# Passes when the anchor arguments name account_custody and no test program.
check() {
  local named=false
  local previous=""
  for arg in "$@"; do
    case "$arg" in
      *test_dex* | *test_hook*) refuse "$@" ;;
    esac
    case "$previous $arg" in
      "-p $PROGRAM" | "--program-name $PROGRAM") named=true ;;
    esac
    case "$arg" in
      "--program-name=$PROGRAM" | "$PROGRAM.so" | */"$PROGRAM.so") named=true ;;
    esac
    previous=$arg
  done
  if [ "$named" != true ]; then
    refuse "$@"
  fi
}

if [ $# -gt 0 ]; then
  case "$(subcommand "$@")" in
    "deploy "* | "program deploy "*) ;;
    *) refuse "$@" ;;
  esac
  check "$@"
else
  command_line=$(anchor_command)
  if [ -z "$command_line" ]; then
    echo "deploy-check: no anchor command found; pass its arguments to check them" >&2
    exit 1
  fi
  read -r -a words <<<"$command_line"
  case "$(subcommand "${words[@]:1}")" in
    "deploy "*) ;;
    *) refuse "${words[@]:1}" ;;
  esac
  check "${words[@]:1}"
fi
