//
// Copyright 2026 IOG.
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

/**
 * Remaining accounts of the instructions that forward accounts.
 *
 * `call_with_grant` and `device_call` forward their remaining accounts to
 * the called program, and the token instructions forward theirs to a
 * transfer hook. The builders take the named accounts only, so the
 * remaining ones are appended afterwards.
 *
 * @module
 */

import {
  downgradeRoleToNonSigner,
  type AccountMeta,
  type Address,
  type Instruction,
  type InstructionWithAccounts,
} from "@solana/kit";

/** Returns `instruction` with `accounts` appended to its accounts. */
export function withRemainingAccounts<
  TInstruction extends Instruction & InstructionWithAccounts<readonly AccountMeta[]>,
>(instruction: TInstruction, accounts: readonly AccountMeta[]): TInstruction {
  return Object.freeze({ ...instruction, accounts: [...instruction.accounts, ...accounts] });
}

/**
 * Returns the accounts of `inner`, the instruction a grant vault signs in
 * `call_with_grant` or `device_call`, as the remaining accounts of that
 * call.
 *
 * The grant vault is passed as a non signer: the program signs for it.
 */
export function getCallAccounts(inner: Instruction, grantVault: Address): AccountMeta[] {
  return (inner.accounts ?? []).map((meta) =>
    meta.address === grantVault
      ? { address: meta.address, role: downgradeRoleToNonSigner(meta.role) }
      : meta,
  );
}
