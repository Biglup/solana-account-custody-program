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
 * Address lookup tables for version 0 transactions.
 *
 * A passkey approval takes about 480 bytes of a transaction, so clients
 * should send it as a version 0 transaction with an address lookup table
 * holding the account's static keys. A table cannot hold the signers, the
 * fee payer or the programs the transaction invokes.
 *
 * @module
 */

import { isSignerRole, type Address, type Instruction } from "@solana/kit";

/**
 * Returns the addresses of `instructions` an address lookup table can
 * hold for a transaction paid by `feePayer`, in order of first use.
 *
 * Signers, the fee payer and the programs the instructions invoke are left
 * out, since the transaction must list them itself.
 */
export function getLookupTableAddresses(
  instructions: readonly Instruction[],
  feePayer: Address,
): Address[] {
  const metas = instructions.flatMap((instruction) => instruction.accounts ?? []);
  const excluded = new Set<Address>([
    feePayer,
    ...instructions.map((instruction) => instruction.programAddress),
    ...metas.filter((meta) => isSignerRole(meta.role)).map((meta) => meta.address),
  ]);
  return [...new Set(metas.map((meta) => meta.address))].filter(
    (address) => !excluded.has(address),
  );
}
