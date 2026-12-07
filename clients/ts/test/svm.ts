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
 * Shared helpers for the client tests.
 *
 * The tests load the built programs into LiteSVM and send real
 * transactions built with the client.
 *
 * @module
 */

import { readFileSync } from "node:fs";
import {
  address,
  appendTransactionMessageInstructions,
  compressTransactionMessageUsingAddressLookupTables,
  createTransactionMessage,
  generateKeyPairSigner,
  getAddressEncoder,
  getBytesEncoder,
  getProgramDerivedAddress,
  getStructEncoder,
  getU32Encoder,
  getU64Encoder,
  getU8Encoder,
  lamports,
  pipe,
  setTransactionMessageFeePayerSigner,
  setTransactionMessageLifetimeUsingBlockhash,
  signTransactionMessageWithSigners,
  AccountRole,
  type AccountSignerMeta,
  type Address,
  type Instruction,
  type InstructionWithData,
  type KeyPairSigner,
  type TransactionSigner,
} from "@solana/kit";
import { getCreateAccountInstruction, getTransferSolInstruction } from "@solana-program/system";
import {
  findAssociatedTokenPda,
  getCreateAssociatedTokenIdempotentInstructionAsync,
  getInitializeMint2Instruction,
  getMintSize,
  getMintToInstruction,
  getTokenDecoder,
  TOKEN_PROGRAM_ADDRESS,
} from "@solana-program/token";
import { FailedTransactionMetadata, LiteSVM } from "litesvm";
import { ACCOUNT_CUSTODY_PROGRAM_ADDRESS } from "../src/index.js";

/** Lamports given to every funded test signer. */
export const FUNDED_LAMPORTS = 100_000_000_000n;

/** Address of the test exchange program. */
export const TEST_DEX_PROGRAM_ADDRESS = address("67PaARWCRJtovmeGYWf5mNoAxeqCu4TRr9b3h4j1L3Yi");

/** Address of the vote program. */
const VOTE_PROGRAM_ADDRESS = address("Vote111111111111111111111111111111111111111");

/** Address of the address lookup table program. */
const LOOKUP_TABLE_PROGRAM_ADDRESS = address("AddressLookupTab1e1111111111111111111111111");

/** Size of a vote account. */
const VOTE_STATE_SIZE = 3762n;

/** Folder of the programs and IDLs `anchor build` writes. */
const TARGET = new URL("../../../target/", import.meta.url);

/** Returns a LiteSVM instance with the account custody program and the test exchange loaded. */
export function setup(): LiteSVM {
  const svm = new LiteSVM();
  svm.addProgramFromFile(
    ACCOUNT_CUSTODY_PROGRAM_ADDRESS,
    new URL("deploy/account_custody.so", TARGET).pathname,
  );
  svm.addProgramFromFile(TEST_DEX_PROGRAM_ADDRESS, new URL("deploy/test_dex.so", TARGET).pathname);
  return svm;
}

/** Creates a new signer holding {@link FUNDED_LAMPORTS}. */
export async function fundedSigner(svm: LiteSVM): Promise<KeyPairSigner> {
  const signer = await generateKeyPairSigner();
  svm.airdrop(signer.address, lamports(FUNDED_LAMPORTS));
  return signer;
}

/** Returns the error code of a failed transaction, or its description. */
function errorOf(result: FailedTransactionMetadata): number | string {
  const error = result.err();
  const inner = typeof error === "object" && "err" in error ? error.err() : undefined;
  return typeof inner === "object" && "code" in inner ? inner.code : result.toString();
}

/**
 * Signs `instructions` with `payer` as fee payer and every signer they
 * name, sends them and returns the custom error code when the transaction
 * fails, or `undefined`.
 *
 * With `lookupTable`, a version 0 transaction loads every address the
 * table holds from it, otherwise the transaction is legacy.
 */
export async function trySend(
  svm: LiteSVM,
  payer: TransactionSigner,
  instructions: readonly Instruction[],
  lookupTable?: { address: Address; addresses: Address[] },
): Promise<number | string | undefined> {
  const lifetime = { blockhash: svm.latestBlockhash(), lastValidBlockHeight: 0n };
  const transaction = lookupTable
    ? await signTransactionMessageWithSigners(
        pipe(
          createTransactionMessage({ version: 0 }),
          (tx) => setTransactionMessageFeePayerSigner(payer, tx),
          (tx) => setTransactionMessageLifetimeUsingBlockhash(lifetime, tx),
          (tx) => appendTransactionMessageInstructions(instructions, tx),
          (tx) =>
            compressTransactionMessageUsingAddressLookupTables(tx, {
              [lookupTable.address]: lookupTable.addresses,
            }),
        ),
      )
    : await signTransactionMessageWithSigners(
        pipe(
          createTransactionMessage({ version: "legacy" }),
          (tx) => setTransactionMessageFeePayerSigner(payer, tx),
          (tx) => setTransactionMessageLifetimeUsingBlockhash(lifetime, tx),
          (tx) => appendTransactionMessageInstructions(instructions, tx),
        ),
      );
  const result = svm.sendTransaction(transaction);
  svm.expireBlockhash();
  return result instanceof FailedTransactionMetadata ? errorOf(result) : undefined;
}

/** Sends `instructions` like {@link trySend} and throws when they fail. */
export async function send(
  svm: LiteSVM,
  payer: TransactionSigner,
  instructions: readonly Instruction[],
  lookupTable?: { address: Address; addresses: Address[] },
): Promise<void> {
  const error = await trySend(svm, payer, instructions, lookupTable);
  if (error !== undefined) {
    throw new Error(`Transaction failed: ${error}`);
  }
}

/** Returns the lamports of `account`. */
export function balance(svm: LiteSVM, account: Address): bigint {
  return svm.getBalance(account) ?? 0n;
}

/** Returns the token amount of the token account at `account`. */
export function tokenAmount(svm: LiteSVM, account: Address): bigint {
  const encoded = svm.getAccount(account);
  return encoded.exists ? getTokenDecoder().decode(encoded.data).amount : 0n;
}

/** Sets the unix timestamp of the cluster clock to `unixTimestamp`. */
export function setTime(svm: LiteSVM, unixTimestamp: bigint): void {
  const clock = svm.getClock();
  clock.unixTimestamp = unixTimestamp;
  svm.setClock(clock);
}

/** Moves the cluster clock to the next epoch. */
export function nextEpoch(svm: LiteSVM): void {
  const clock = svm.getClock();
  clock.epoch += 1n;
  svm.setClock(clock);
}

/** Returns the unix timestamp of the cluster clock. */
export function now(svm: LiteSVM): bigint {
  return svm.getClock().unixTimestamp;
}

/** Transfers `amount` lamports from `from` to `to`. */
export async function transferSol(
  svm: LiteSVM,
  from: TransactionSigner,
  to: Address,
  amount: bigint,
): Promise<void> {
  await send(svm, from, [getTransferSolInstruction({ source: from, destination: to, amount })]);
}

/** Creates an SPL Token mint of 6 decimals whose mint authority is `authority`. */
export async function createMint(svm: LiteSVM, authority: TransactionSigner): Promise<Address> {
  const mint = await generateKeyPairSigner();
  const space = BigInt(getMintSize());
  await send(svm, authority, [
    getCreateAccountInstruction({
      payer: authority,
      newAccount: mint,
      lamports: svm.minimumBalanceForRentExemption(space),
      space,
      programAddress: TOKEN_PROGRAM_ADDRESS,
    }),
    getInitializeMint2Instruction({
      mint: mint.address,
      decimals: 6,
      mintAuthority: authority.address,
    }),
  ]);
  return mint.address;
}

/** Creates the associated token account of `owner` for `mint`, paid by `payer`. */
export async function createAta(
  svm: LiteSVM,
  payer: TransactionSigner,
  mint: Address,
  owner: Address,
): Promise<Address> {
  await send(svm, payer, [
    await getCreateAssociatedTokenIdempotentInstructionAsync({ payer, mint, owner }),
  ]);
  const [ata] = await findAssociatedTokenPda({ mint, owner, tokenProgram: TOKEN_PROGRAM_ADDRESS });
  return ata;
}

/** Mints `amount` tokens of `mint` to `token`, signed by the mint authority. */
export async function mintTo(
  svm: LiteSVM,
  authority: TransactionSigner,
  mint: Address,
  token: Address,
  amount: bigint,
): Promise<void> {
  await send(svm, authority, [
    getMintToInstruction({ mint, token, mintAuthority: authority, amount }),
  ]);
}

/** Creates a vote account delegations can point to, paid by `payer`. */
export async function createVoteAccount(svm: LiteSVM, payer: KeyPairSigner): Promise<Address> {
  const vote = await generateKeyPairSigner();
  const node: AccountSignerMeta = {
    address: payer.address,
    role: AccountRole.READONLY_SIGNER,
    signer: payer,
  };
  const addressEncoder = getAddressEncoder();
  const data = getStructEncoder([
    ["variant", getU32Encoder()],
    ["node", getBytesEncoder()],
    ["voter", getBytesEncoder()],
    ["withdrawer", getBytesEncoder()],
    ["commission", getU8Encoder()],
  ]).encode({
    variant: 0,
    node: addressEncoder.encode(payer.address),
    voter: addressEncoder.encode(payer.address),
    withdrawer: addressEncoder.encode(payer.address),
    commission: 0,
  });
  await send(svm, payer, [
    getCreateAccountInstruction({
      payer,
      newAccount: vote,
      lamports: svm.minimumBalanceForRentExemption(VOTE_STATE_SIZE),
      space: VOTE_STATE_SIZE,
      programAddress: VOTE_PROGRAM_ADDRESS,
    }),
    {
      programAddress: VOTE_PROGRAM_ADDRESS,
      accounts: [
        { address: vote.address, role: AccountRole.WRITABLE },
        {
          address: address("SysvarRent111111111111111111111111111111111"),
          role: AccountRole.READONLY,
        },
        {
          address: address("SysvarC1ock11111111111111111111111111111111"),
          role: AccountRole.READONLY,
        },
        node,
      ],
      data,
    },
  ]);
  return vote.address;
}

/**
 * Creates an address lookup table holding `addresses` and moves to the
 * next slot, where they are active.
 *
 * The table's data is its 56 byte header, the lookup table variant, no
 * deactivation slot, the last extended slot, its start index, the table
 * itself as authority and two padding bytes, followed by the addresses.
 */
export async function createLookupTable(svm: LiteSVM, addresses: Address[]): Promise<Address> {
  const table = (await generateKeyPairSigner()).address;
  const slot = svm.getClock().slot;
  const addressEncoder = getAddressEncoder();
  const data = new Uint8Array([
    ...getU32Encoder().encode(1),
    ...getU64Encoder().encode(0xffff_ffff_ffff_ffffn),
    ...getU64Encoder().encode(slot),
    0,
    1,
    ...addressEncoder.encode(table),
    0,
    0,
    ...addresses.flatMap((entry) => [...addressEncoder.encode(entry)]),
  ]);
  svm.setAccount({
    address: table,
    data,
    executable: false,
    lamports: lamports(svm.minimumBalanceForRentExemption(BigInt(data.length))),
    programAddress: LOOKUP_TABLE_PROGRAM_ADDRESS,
    space: BigInt(data.length),
  });
  svm.warpToSlot(slot + 1n);
  return table;
}

/** Returns the discriminator of instruction `name` of the test exchange. */
function testDexDiscriminator(name: string): Uint8Array {
  const idl = JSON.parse(readFileSync(new URL("idl/test_dex.json", TARGET), "utf8")) as {
    instructions: { name: string; discriminator: number[] }[];
  };
  const instruction = idl.instructions.find((entry) => entry.name === name);
  if (!instruction) {
    throw new Error(`No test exchange instruction ${name}`);
  }
  return Uint8Array.from(instruction.discriminator);
}

/** A pool of the test exchange that pays mint B for mint A at a fixed rate. */
export type Pool = {
  /** Mint authority of both mints. */
  issuer: KeyPairSigner;
  /** Mint the pool takes in a swap. */
  mintA: Address;
  /** Mint the pool pays out in a swap. */
  mintB: Address;
  /** Pool token account of mint A. */
  poolA: Address;
  /** Pool token account of mint B. */
  poolB: Address;
};

/** Returns the pool PDA of the test exchange, authority of the pool token accounts. */
async function poolPda(): Promise<Address> {
  const [pda] = await getProgramDerivedAddress({
    programAddress: TEST_DEX_PROGRAM_ADDRESS,
    seeds: ["pool"],
  });
  return pda;
}

/** Creates mints A and B and the pool token accounts, with `liquidity` of mint B in the pool. */
export async function createPool(svm: LiteSVM, liquidity: bigint): Promise<Pool> {
  const issuer = await fundedSigner(svm);
  const mintA = await createMint(svm, issuer);
  const mintB = await createMint(svm, issuer);
  const pool = await poolPda();
  const poolA = await createAta(svm, issuer, mintA, pool);
  const poolB = await createAta(svm, issuer, mintB, pool);
  await mintTo(svm, issuer, mintB, poolB, liquidity);
  return { issuer, mintA, mintB, poolA, poolB };
}

/**
 * Builds a test exchange `swap` of `amountIn` of mint A from `userA`, a
 * token account of `user`, for mint B paid to `userB`.
 */
export async function swapInstruction(
  pool: Pool,
  user: Address,
  userA: Address,
  userB: Address,
  amountIn: bigint,
): Promise<Instruction & InstructionWithData<Uint8Array>> {
  const amounts = getStructEncoder([
    ["amountIn", getU64Encoder()],
    ["minOut", getU64Encoder()],
  ]).encode({ amountIn, minOut: 0n });
  return {
    programAddress: TEST_DEX_PROGRAM_ADDRESS,
    accounts: [
      { address: user, role: AccountRole.READONLY_SIGNER },
      { address: await poolPda(), role: AccountRole.READONLY },
      { address: pool.mintA, role: AccountRole.READONLY },
      { address: pool.mintB, role: AccountRole.READONLY },
      { address: userA, role: AccountRole.WRITABLE },
      { address: userB, role: AccountRole.WRITABLE },
      { address: pool.poolA, role: AccountRole.WRITABLE },
      { address: pool.poolB, role: AccountRole.WRITABLE },
      { address: TOKEN_PROGRAM_ADDRESS, role: AccountRole.READONLY },
    ],
    data: new Uint8Array([...testDexDiscriminator("swap"), ...amounts]),
  };
}
