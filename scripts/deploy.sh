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

# Deploys target/verifiable/account_custody.so, after the deploy check.
#
# Usage: scripts/deploy.sh [ANCHOR_PROGRAM_DEPLOY_ARGS...]
#
# Passes its arguments to `anchor program deploy` after the path of the
# verifiable binary, once scripts/deploy-check.sh accepts them.

set -euo pipefail

readonly BINARY="target/verifiable/account_custody.so"

bash "$(dirname -- "$0")/deploy-check.sh" program deploy "$BINARY" "$@"
anchor program deploy "$BINARY" "$@"
