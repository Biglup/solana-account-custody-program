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
 * The challenge a passkey signs to approve an instruction.
 *
 * The challenge binds the approval to the program, the account, the
 * account's nonce, the approval's `validUntil`, the instruction data
 * without its `passkeys` argument, and the instruction's accounts with the
 * signer and writable flags the instructions sysvar shows for the
 * transaction that carries it.
 *
 * @module
 */

import {
  getAddressEncoder,
  getBase64Decoder,
  getI64Encoder,
  getU64Encoder,
  getUtf8Encoder,
  isSignerRole,
  isWritableRole,
  type Address,
  type Instruction,
  type InstructionWithAccounts,
  type InstructionWithData,
  type AccountMeta,
  type ReadonlyUint8Array,
} from "@solana/kit";
import { concatBytes, sha256 } from "./bytes.js";
import { ACCOUNT_CUSTODY_PROGRAM_ADDRESS } from "./generated/index.js";

/** Domain tag that starts the hashed challenge of a passkey approval. */
export const PASSKEY_DOMAIN = "solana-account-custody";

/**
 * Longest time, in seconds, a passkey approval can stay valid: its
 * `validUntil` is at most this far ahead of the cluster clock when the
 * approved instruction runs.
 */
export const MAX_APPROVAL_AGE = 600n;

/** Challenge flag of an account whose signature the transaction requires. */
export const SIGNER_FLAG = 0x01;

/** Challenge flag of an account the transaction locks as writable. */
export const WRITABLE_FLAG = 0x02;

/** Length of the borsh encoding of an empty `passkeys` argument. */
const NO_PASSKEYS_LEN = 4;

/** Address of the upgradeable BPF loader. */
const UPGRADEABLE_LOADER = "BPFLoaderUpgradeab1e11111111111111111111111";

/**
 * Accounts the runtime never locks as writable: the builtin programs, the
 * sysvars and the native loader.
 */
const RESERVED_ACCOUNTS: ReadonlySet<string> = new Set([
  "AddressLookupTab1e1111111111111111111111111",
  "BPFLoader2111111111111111111111111111111111",
  "BPFLoader1111111111111111111111111111111111",
  UPGRADEABLE_LOADER,
  "ComputeBudget111111111111111111111111111111",
  "Config1111111111111111111111111111111111111",
  "Ed25519SigVerify111111111111111111111111111",
  "Feature111111111111111111111111111111111111",
  "LoaderV411111111111111111111111111111111111",
  "KeccakSecp256k11111111111111111111111111111",
  "Secp256r1SigVerify1111111111111111111111111",
  "StakeConfig11111111111111111111111111111111",
  "Stake11111111111111111111111111111111111111",
  "11111111111111111111111111111111",
  "Vote111111111111111111111111111111111111111",
  "ZkE1Gama1Proof11111111111111111111111111111",
  "ZkTokenProof1111111111111111111111111111111",
  "SysvarC1ock11111111111111111111111111111111",
  "SysvarEpochRewards1111111111111111111111111",
  "SysvarEpochSchedu1e111111111111111111111111",
  "SysvarFees111111111111111111111111111111111",
  "Sysvar1nstructions1111111111111111111111111",
  "SysvarLastRestartS1ot1111111111111111111111",
  "SysvarRecentB1ockHashes11111111111111111111",
  "SysvarRent111111111111111111111111111111111",
  "SysvarRewards111111111111111111111111111111",
  "SysvarS1otHashes111111111111111111111111111",
  "SysvarS1otHistory11111111111111111111111111",
  "SysvarStakeHistory1111111111111111111111111",
  "NativeLoader1111111111111111111111111111111",
  "Sysvar1111111111111111111111111111111111111",
]);

/** An instruction with accounts and data, as the program receives it. */
export type FullInstruction = Instruction &
  InstructionWithAccounts<readonly AccountMeta[]> &
  InstructionWithData<ReadonlyUint8Array>;

/** An account of the approved instruction with its challenge flags. */
export type ChallengeAccount = {
  /** Address of the account. */
  address: Address;
  /** {@link SIGNER_FLAG} and {@link WRITABLE_FLAG}, as the transaction sets them. */
  flags: number;
};

/** The transaction that carries an approved instruction. */
export type ChallengeTransaction = {
  /** Fee payer of the transaction. */
  feePayer: Address;
  /** Every instruction of the transaction, the approved one included. */
  instructions: readonly Instruction[];
};

/** What a passkey approval binds to, besides the instruction. */
export type ChallengeInput = {
  /** Address of the `CustodyAccount`. */
  account: Address;
  /** The account's `nonce` when the instruction runs. */
  nonce: bigint;
  /** Unix timestamp after which the approval is no longer valid. */
  validUntil: bigint;
  /** Address of the program, the account custody program by default. */
  programAddress?: Address;
};

/**
 * Returns the challenge flags of `account` in `transaction`, as the
 * instructions sysvar shows them.
 *
 * The account is a signer when the transaction requires its signature,
 * as fee payer or in any instruction. It is writable when it is the fee
 * payer or any instruction marks it writable, unless it is a reserved
 * account, such as a sysvar or a builtin program, or a program the
 * transaction invokes while the upgradeable loader is not among its
 * accounts.
 */
export function getAccountFlags(account: Address, transaction: ChallengeTransaction): number {
  const { feePayer, instructions } = transaction;
  const metas = instructions.flatMap((instruction) => instruction.accounts ?? []);
  const matching = metas.filter((meta) => meta.address === account);
  const isFeePayer = account === feePayer;
  const signer = isFeePayer || matching.some((meta) => isSignerRole(meta.role));
  const marked = isFeePayer || matching.some((meta) => isWritableRole(meta.role));
  const invoked = instructions.some((instruction) => instruction.programAddress === account);
  const loaderPresent =
    feePayer === UPGRADEABLE_LOADER ||
    instructions.some((instruction) => instruction.programAddress === UPGRADEABLE_LOADER) ||
    metas.some((meta) => meta.address === UPGRADEABLE_LOADER);
  const writable = marked && !RESERVED_ACCOUNTS.has(account) && !(invoked && !loaderPresent);
  return (signer ? SIGNER_FLAG : 0) | (writable ? WRITABLE_FLAG : 0);
}

/**
 * Returns the accounts of `instruction` in order, with their flags in
 * `transaction`, as the challenge covers them.
 */
export function getChallengeAccounts(
  instruction: FullInstruction,
  transaction: ChallengeTransaction,
): ChallengeAccount[] {
  return instruction.accounts.map((meta) => ({
    address: meta.address,
    flags: getAccountFlags(meta.address, transaction),
  }));
}

/**
 * Returns the data of `instruction`, built with an empty `passkeys`
 * argument, without that argument.
 *
 * Throws when the data does not end with an empty `passkeys` argument.
 */
export function getInstructionDataPrefix(
  instruction: InstructionWithData<ReadonlyUint8Array>,
): Uint8Array {
  const { data } = instruction;
  const end = data.length - NO_PASSKEYS_LEN;
  if (end < 0 || data.subarray(end).some((byte) => byte !== 0)) {
    throw new Error("Instruction data does not end with an empty passkeys argument");
  }
  return new Uint8Array(data.subarray(0, end));
}

/**
 * Returns the challenge digest of an approval of `input`, from the
 * challenge accounts and the instruction data prefix.
 *
 * The digest is the SHA-256 of {@link PASSKEY_DOMAIN}, the program address,
 * the account, the nonce as a little endian `u64`, `validUntil` as a little
 * endian `i64`, the SHA-256 of each account's key followed by its flags,
 * and the SHA-256 of the data prefix.
 */
export async function computeChallenge(
  input: ChallengeInput & {
    /** The instruction's accounts with their flags, in order. */
    accounts: readonly ChallengeAccount[];
    /** The instruction data without its `passkeys` argument. */
    dataPrefix: ReadonlyUint8Array;
  },
): Promise<Uint8Array> {
  const addressEncoder = getAddressEncoder();
  const accounts = concatBytes(
    input.accounts.flatMap((account) => [
      addressEncoder.encode(account.address),
      Uint8Array.of(account.flags),
    ]),
  );
  return sha256(
    concatBytes([
      getUtf8Encoder().encode(PASSKEY_DOMAIN),
      addressEncoder.encode(input.programAddress ?? ACCOUNT_CUSTODY_PROGRAM_ADDRESS),
      addressEncoder.encode(input.account),
      getU64Encoder().encode(input.nonce),
      getI64Encoder().encode(input.validUntil),
      await sha256(accounts),
      await sha256(input.dataPrefix),
    ]),
  );
}

/**
 * Returns the challenge digest a passkey signs to approve `instruction`,
 * built with an empty `passkeys` argument, in a transaction paid by
 * `feePayer`.
 *
 * `instructions` lists every instruction of the transaction, by default
 * `instruction` alone; their accounts and programs set the flags. The
 * digest is the WebAuthn challenge to request the assertion with.
 */
export async function getPasskeyChallenge(
  input: ChallengeInput & {
    /** The approved instruction, built with an empty `passkeys` argument. */
    instruction: FullInstruction;
    /** Fee payer of the transaction. */
    feePayer: Address;
    /** Every instruction of the transaction, the approved one included. */
    instructions?: readonly Instruction[];
  },
): Promise<Uint8Array> {
  const transaction = {
    feePayer: input.feePayer,
    instructions: input.instructions ?? [input.instruction],
  };
  return computeChallenge({
    ...input,
    accounts: getChallengeAccounts(input.instruction, transaction),
    dataPrefix: getInstructionDataPrefix(input.instruction),
  });
}

/**
 * Returns the base64url encoding, without padding, of a challenge digest,
 * as the client data of the assertion holds it.
 */
export function encodeChallenge(digest: ReadonlyUint8Array): string {
  return getBase64Decoder()
    .decode(digest)
    .replace(/\+/g, "-")
    .replace(/\//g, "_")
    .replace(/=+$/, "");
}
