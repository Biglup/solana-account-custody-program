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
 * End to end tests of every instruction built by the client.
 *
 * Each test runs the built program in LiteSVM: an account is created,
 * funded and used through the generated builders, with the effects read
 * back from the program's accounts.
 *
 * @module
 */

import { p256 } from "@noble/curves/nist.js";
import { generateKeyPairSigner, none, some, type Address, type KeyPairSigner } from "@solana/kit";
import { findAssociatedTokenPda, TOKEN_PROGRAM_ADDRESS } from "@solana-program/token";
import type { LiteSVM } from "litesvm";
import { describe, expect, it } from "vitest";
import {
  ACCOUNT_CUSTODY_ERROR__CAP_EXCEEDED,
  ACCOUNT_CUSTODY_ERROR__GRANT_DEAD,
  ACCOUNT_CUSTODY_ERROR__NOT_ENOUGH_APPROVALS,
  device,
  encodeChallenge,
  findAccountPda,
  findGrantPda,
  findGrantVaultPda,
  findStakeAccountPda,
  findVaultPda,
  getCallAccounts,
  getCallWithGrantInstruction,
  getCloseGrantInstructionAsync,
  getCreateAccountInstructionAsync,
  getCustodyAccountDecoder,
  getDeactivateStakeInstructionAsync,
  getDeviceCallInstructionAsync,
  getFundGrantInstructionAsync,
  getGrantDecoder,
  getIssueGrantInstruction,
  getLookupTableAddresses,
  getPasskeyApproval,
  getPasskeyChallenge,
  getRenewGrantInstruction,
  getRevokeAllGrantsInstruction,
  getSetDevicesInstruction,
  getSpendSolInstructionAsync,
  getSpendTokenInstructionAsync,
  getStakeSolInstructionAsync,
  getSweepGrantVaultInstructionAsync,
  getWithdrawSolInstructionAsync,
  getWithdrawStakeInstructionAsync,
  getWithdrawTokenInstructionAsync,
  withPasskeyApprovals,
  withRemainingAccounts,
  type CustodyAccount,
  type Grant,
  type IssueGrantInstructionDataArgs,
} from "../src/index.js";
import {
  balance,
  createAta,
  createLookupTable,
  createMint,
  createPool,
  createVoteAccount,
  fundedSigner,
  mintTo,
  nextEpoch,
  now,
  send,
  setup,
  swapInstruction,
  TEST_DEX_PROGRAM_ADDRESS,
  tokenAmount,
  transferSol,
  trySend,
} from "./svm.js";

/** Lamports deposited to the vault. */
const DEPOSIT = 10_000_000_000n;

/** Lamports or tokens moved by each spend or withdrawal. */
const AMOUNT = 1_000_000n;

/** Tokens of mint B the test exchange pool holds. */
const LIQUIDITY = 1_000_000_000_000n;

/** Lamports staked from the vault. */
const STAKE = 2_000_000_000n;

/** Seconds a grant or a passkey approval stays valid. */
const VALIDITY = 3600n;

/** An account of an owner device with {@link DEPOSIT} lamports in its vault. */
type Fixture = {
  /** The LiteSVM instance running the program. */
  svm: LiteSVM;
  /** Owner of the account, its first device and the fee payer. */
  owner: KeyPairSigner;
  /** Address of the account. */
  account: Address;
  /** Vault of the account. */
  vault: Address;
};

/**
 * Creates an account whose devices are the owner and, when given, the
 * passkey of compressed key `passkey`, with a threshold of 1.
 */
async function fixture(passkey?: Uint8Array): Promise<Fixture> {
  const svm = setup();
  const owner = await fundedSigner(svm);
  const [account] = await findAccountPda({ owner: owner.address });
  const [vault] = await findVaultPda({ account });
  const devices = [device("Ed25519", [owner.address])];
  await send(svm, owner, [
    await getCreateAccountInstructionAsync({
      owner,
      payer: owner,
      devices: passkey ? [...devices, device("Secp256r1", [passkey])] : devices,
      threshold: 1,
    }),
  ]);
  await transferSol(svm, owner, vault, DEPOSIT);
  return { svm, owner, account, vault };
}

/** Returns the state of the account at `address`. */
function custodyAccount(svm: LiteSVM, address: Address): CustodyAccount {
  const encoded = svm.getAccount(address);
  if (!encoded.exists) {
    throw new Error(`No account at ${address}`);
  }
  return getCustodyAccountDecoder().decode(encoded.data);
}

/** Returns the grant at `address`. */
function grant(svm: LiteSVM, address: Address): Grant {
  const encoded = svm.getAccount(address);
  if (!encoded.exists) {
    throw new Error(`No grant at ${address}`);
  }
  return getGrantDecoder().decode(encoded.data);
}

/**
 * Has the owner issue a grant to `grantee` at the account's next grant id
 * with `terms`, and returns the grant id and address.
 */
async function issueGrant(
  { svm, owner, account }: Fixture,
  grantee: Address,
  terms: Partial<IssueGrantInstructionDataArgs> = {},
): Promise<[bigint, Address]> {
  const grantId = custodyAccount(svm, account).nextGrantId;
  const [address] = await findGrantPda({ account, grantId });
  await send(svm, owner, [
    getIssueGrantInstruction({
      device: owner,
      payer: owner,
      account,
      grant: address,
      grantee,
      mint: none(),
      perCallCap: AMOUNT,
      cap: 2n * AMOUNT,
      period: 0,
      expiresAt: now(svm) + VALIDITY,
      recipients: [],
      programs: [],
      ...terms,
    }),
  ]);
  return [grantId, address];
}

describe("devices", () => {
  it("withdraws SOL and replaces the devices and the threshold", async () => {
    const f = await fixture();
    const { svm, owner, account } = f;
    const second = await generateKeyPairSigner();
    const destination = (await generateKeyPairSigner()).address;

    await send(svm, owner, [
      await getWithdrawSolInstructionAsync({ device: owner, account, destination, amount: AMOUNT }),
      getSetDevicesInstruction({
        device: owner,
        account,
        devices: [device("Ed25519", [owner.address]), device("Ed25519", [second.address])],
        threshold: 2,
      }),
    ]);
    const alone = await trySend(svm, owner, [
      await getWithdrawSolInstructionAsync({ device: owner, account, destination, amount: AMOUNT }),
    ]);
    await send(svm, owner, [
      await getWithdrawSolInstructionAsync({
        device: owner,
        secondDevice: second,
        account,
        destination,
        amount: AMOUNT,
      }),
    ]);

    expect(alone).toBe(ACCOUNT_CUSTODY_ERROR__NOT_ENOUGH_APPROVALS);
    expect(custodyAccount(svm, account).threshold).toBe(2);
    expect(balance(svm, destination)).toBe(2n * AMOUNT);
  });

  it("approves with a passkey in a version 0 transaction with a lookup table", async () => {
    const secret = p256.utils.randomSecretKey();
    const publicKey = p256.getPublicKey(secret, true);
    const { svm, account } = await fixture(publicKey);
    const relayer = await fundedSigner(svm);
    const destination = (await generateKeyPairSigner()).address;
    const instruction = await getWithdrawSolInstructionAsync({
      account,
      destination,
      amount: AMOUNT,
    });
    const validUntil = now(svm) + 120n;
    const challenge = await getPasskeyChallenge({
      account,
      nonce: custodyAccount(svm, account).nonce,
      validUntil,
      instruction,
      feePayer: relayer.address,
    });
    const authenticatorData = new Uint8Array([...new Uint8Array(32), 0x01, 0, 0, 0, 1]);
    const clientDataJson = new TextEncoder().encode(
      `{"type":"webauthn.get","challenge":"${encodeChallenge(challenge)}","origin":"https://wallet.example.com","crossOrigin":false}`,
    );
    const clientDataHash = new Uint8Array(await crypto.subtle.digest("SHA-256", clientDataJson));
    const signature = p256.sign(new Uint8Array([...authenticatorData, ...clientDataHash]), secret, {
      lowS: false,
      format: "der",
    });
    const { approval, precompileInstruction } = await getPasskeyApproval(
      { publicKey, authenticatorData, clientDataJson, signature },
      validUntil,
      0,
    );
    const instructions = [precompileInstruction, withPasskeyApprovals(instruction, [approval])];
    const addresses = getLookupTableAddresses(instructions, relayer.address);
    const table = await createLookupTable(svm, addresses);

    await send(svm, relayer, instructions, { address: table, addresses });

    expect(balance(svm, destination)).toBe(AMOUNT);
    expect(custodyAccount(svm, account).nonce).toBe(1n);
    expect(addresses).toContain(account);
  });
});

describe("grants", () => {
  it("issues, spends, renews and closes a SOL grant", async () => {
    const f = await fixture();
    const { svm, owner, account, vault } = f;
    const agent = await fundedSigner(svm);
    const recipient = (await generateKeyPairSigner()).address;
    const [, address] = await issueGrant(f, agent.address);
    const spend = () =>
      getSpendSolInstructionAsync({
        grantee: agent,
        account,
        grant: address,
        destination: recipient,
        amount: AMOUNT,
      });

    await send(svm, agent, [await spend(), await spend()]);
    const exceeded = await trySend(svm, agent, [await spend()]);
    await send(svm, owner, [
      getRenewGrantInstruction({
        device: owner,
        account,
        grant: address,
        perCallCap: AMOUNT,
        cap: AMOUNT,
        period: 60,
        expiresAt: now(svm) + VALIDITY,
        recipients: [recipient],
        programs: [],
      }),
    ]);
    await send(svm, agent, [await spend()]);
    const renewed = grant(svm, address);
    const before = balance(svm, vault);
    await send(svm, owner, [
      await getCloseGrantInstructionAsync({ device: owner, account, grant: address }),
    ]);

    expect(exceeded).toBe(ACCOUNT_CUSTODY_ERROR__CAP_EXCEEDED);
    expect(renewed.remaining).toBe(0n);
    expect(renewed.recipients).toEqual([recipient]);
    expect(balance(svm, recipient)).toBe(3n * AMOUNT);
    expect(svm.getAccount(address).exists).toBe(false);
    expect(balance(svm, vault)).toBeGreaterThan(before);
  });

  it("revokes every grant", async () => {
    const f = await fixture();
    const { svm, owner, account } = f;
    const agent = await fundedSigner(svm);
    const [, address] = await issueGrant(f, agent.address);

    await send(svm, owner, [getRevokeAllGrantsInstruction({ device: owner, account })]);
    const error = await trySend(svm, agent, [
      await getSpendSolInstructionAsync({
        grantee: agent,
        account,
        grant: address,
        destination: owner.address,
        amount: AMOUNT,
      }),
    ]);

    expect(error).toBe(ACCOUNT_CUSTODY_ERROR__GRANT_DEAD);
    expect(custodyAccount(svm, account).generation).toBe(1n);
  });
});

describe("tokens", () => {
  it("withdraws tokens and spends them under a token grant", async () => {
    const f = await fixture();
    const { svm, owner, account, vault } = f;
    const agent = await fundedSigner(svm);
    const mint = await createMint(svm, owner);
    const vaultToken = await createAta(svm, owner, mint, vault);
    const ownerToken = await createAta(svm, owner, mint, owner.address);
    const agentToken = await createAta(svm, owner, mint, agent.address);
    await mintTo(svm, owner, mint, vaultToken, 10n * AMOUNT);
    const [, address] = await issueGrant(f, agent.address, { mint: some(mint) });

    await send(svm, owner, [
      await getWithdrawTokenInstructionAsync({
        device: owner,
        account,
        mint,
        destination: ownerToken,
        tokenProgram: TOKEN_PROGRAM_ADDRESS,
        amount: AMOUNT,
      }),
    ]);
    await send(svm, agent, [
      await getSpendTokenInstructionAsync({
        grantee: agent,
        account,
        grant: address,
        mint,
        destination: agentToken,
        tokenProgram: TOKEN_PROGRAM_ADDRESS,
        amount: AMOUNT,
      }),
    ]);

    expect(tokenAmount(svm, ownerToken)).toBe(AMOUNT);
    expect(tokenAmount(svm, agentToken)).toBe(AMOUNT);
    expect(tokenAmount(svm, vaultToken)).toBe(8n * AMOUNT);
    expect(grant(svm, address).remaining).toBe(AMOUNT);
  });

  it("calls the test exchange through a grant vault and sweeps it", async () => {
    const f = await fixture();
    const { svm, owner, account, vault } = f;
    const agent = await fundedSigner(svm);
    const pool = await createPool(svm, LIQUIDITY);
    const vaultA = await createAta(svm, owner, pool.mintA, vault);
    const vaultB = await createAta(svm, owner, pool.mintB, vault);
    await mintTo(svm, pool.issuer, pool.mintA, vaultA, 10n * AMOUNT);
    const [grantId, address] = await issueGrant(f, agent.address, {
      mint: some(pool.mintA),
      programs: [TEST_DEX_PROGRAM_ADDRESS],
    });
    const [grantVault] = await findGrantVaultPda({ account, grantId });
    const [grantVaultA] = await findAssociatedTokenPda({
      mint: pool.mintA,
      owner: grantVault,
      tokenProgram: TOKEN_PROGRAM_ADDRESS,
    });
    const grantVaultB = await createAta(svm, owner, pool.mintB, grantVault);
    const swap = await swapInstruction(pool, grantVault, grantVaultA, grantVaultB, AMOUNT);

    await send(svm, owner, [
      await getFundGrantInstructionAsync({
        device: owner,
        payer: owner,
        account,
        grant: address,
        grantVault,
        mint: pool.mintA,
        tokenProgram: TOKEN_PROGRAM_ADDRESS,
        amount: 3n * AMOUNT,
      }),
    ]);
    await send(svm, agent, [
      withRemainingAccounts(
        getCallWithGrantInstruction({
          grantee: agent,
          account,
          grant: address,
          grantVault,
          targetProgram: TEST_DEX_PROGRAM_ADDRESS,
          data: swap.data,
        }),
        getCallAccounts(swap, grantVault),
      ),
    ]);
    await send(svm, owner, [
      withRemainingAccounts(
        await getDeviceCallInstructionAsync({
          device: owner,
          account,
          targetProgram: TEST_DEX_PROGRAM_ADDRESS,
          grantId,
          data: swap.data,
        }),
        getCallAccounts(swap, grantVault),
      ),
    ]);
    const swapped = tokenAmount(svm, grantVaultB);
    await send(svm, owner, [
      await getSweepGrantVaultInstructionAsync({
        device: owner,
        account,
        mint: pool.mintB,
        source: grantVaultB,
        tokenProgram: TOKEN_PROGRAM_ADDRESS,
        grantId,
      }),
    ]);

    expect(grant(svm, address).remaining).toBe(AMOUNT);
    expect(tokenAmount(svm, grantVaultA)).toBe(AMOUNT);
    expect(swapped).toBe(4n * AMOUNT);
    expect(tokenAmount(svm, vaultB)).toBe(swapped);
    expect(svm.getAccount(grantVaultB).exists).toBe(false);
  });
});

describe("staking", () => {
  it("stakes, deactivates and withdraws back to the vault", async () => {
    const { svm, owner, account, vault } = await fixture();
    const vote = await createVoteAccount(svm, owner);
    const [stakeAccount] = await findStakeAccountPda({ account, index: 0 });
    const before = balance(svm, vault);

    await send(svm, owner, [
      await getStakeSolInstructionAsync({
        device: owner,
        account,
        voteAccount: vote,
        index: 0,
        amount: STAKE,
      }),
    ]);
    const staked = balance(svm, stakeAccount);
    nextEpoch(svm);
    await send(svm, owner, [
      await getDeactivateStakeInstructionAsync({ device: owner, account, index: 0 }),
    ]);
    nextEpoch(svm);
    await send(svm, owner, [
      await getWithdrawStakeInstructionAsync({ device: owner, account, index: 0, amount: staked }),
    ]);

    expect(staked).toBeGreaterThan(STAKE);
    expect(balance(svm, vault)).toBe(before);
    expect(svm.getAccount(stakeAccount).exists).toBe(false);
  });
});
