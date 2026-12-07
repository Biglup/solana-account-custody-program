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
 * Parity of the client with the program's test vectors.
 *
 * The vectors are those of the design document, produced by the Rust
 * tests: the challenge of a fixed input, and a passkey approved
 * `withdraw_sol` built byte for byte and then run.
 *
 * @module
 */

import { p256 } from "@noble/curves/nist.js";
import {
  AccountRole,
  createKeyPairSignerFromPrivateKeyBytes,
  getAddressDecoder,
  getBase16Decoder,
  getBase16Encoder,
  getUtf8Encoder,
  lamports,
  type Address,
  type ReadonlyUint8Array,
} from "@solana/kit";
import { describe, expect, it } from "vitest";
import {
  computeChallenge,
  device,
  encodeChallenge,
  findAccountPda,
  findVaultPda,
  getAccountFlags,
  getChallengeAccounts,
  getCreateAccountInstructionAsync,
  compressPublicKey,
  getInstructionDataPrefix,
  getPasskeyApproval,
  getPasskeyChallenge,
  getRawSignature,
  getWithdrawSolInstructionAsync,
  withPasskeyApprovals,
  SIGNER_FLAG,
  WRITABLE_FLAG,
} from "../src/index.js";
import {
  balance,
  FUNDED_LAMPORTS,
  fundedSigner,
  send,
  setTime,
  setup,
  transferSol,
} from "./svm.js";

/** Cluster time of the client vector. */
const VECTOR_TIME = 1_700_000_000n;

/** Seconds the client vector's approval stays valid. */
const VALIDITY = 120n;

/** Lamports the client vector withdraws. */
const AMOUNT = 10_000_000n;

/** Order of the P-256 curve. */
const CURVE_ORDER = 0xffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551n;

/** Origin of the site that requests the assertion. */
const ORIGIN = "https://wallet.example.com";

/** Returns the bytes of `hex`. */
function bytes(hex: string): Uint8Array {
  return new Uint8Array(getBase16Encoder().encode(hex));
}

/** Returns the hex encoding of `data`. */
function hex(data: ReadonlyUint8Array): string {
  return getBase16Decoder().decode(data);
}

/** Returns the address whose 32 bytes are all `byte`. */
function filledAddress(byte: number): Address {
  return getAddressDecoder().decode(new Uint8Array(32).fill(byte));
}

/** The passkey of the client vector, derived from a fixed secret. */
async function vectorPasskey(): Promise<Uint8Array> {
  return new Uint8Array(await crypto.subtle.digest("SHA-256", getUtf8Encoder().encode("passkey")));
}

/**
 * Returns the authenticator data and the client data of a browser
 * assertion over `challenge`.
 */
async function assertionData(challenge: string): Promise<[Uint8Array, Uint8Array]> {
  const rpIdHash = await crypto.subtle.digest(
    "SHA-256",
    getUtf8Encoder().encode("wallet.example.com"),
  );
  const authenticatorData = new Uint8Array([...new Uint8Array(rpIdHash), 0x01, 0, 0, 0, 1]);
  const clientData = `{"type":"webauthn.get","challenge":"${challenge}","origin":"${ORIGIN}","crossOrigin":false}`;
  return [authenticatorData, new Uint8Array(getUtf8Encoder().encode(clientData))];
}

describe("challenge", () => {
  it("matches the program's test vector", async () => {
    const digest = await computeChallenge({
      account: filledAddress(3),
      nonce: 5n,
      validUntil: VECTOR_TIME,
      accounts: [
        { address: filledAddress(1), flags: SIGNER_FLAG | WRITABLE_FLAG },
        { address: filledAddress(2), flags: 0 },
      ],
      dataPrefix: bytes("070809"),
    });

    expect(encodeChallenge(digest)).toBe("qEny_XD7573kxUwJDfWjQS52w0A-NxIvHD1D5SaXR28");
  });

  it("takes the flags from the whole transaction", () => {
    const payer = filledAddress(5);
    const device = filledAddress(6);
    const clock = "SysvarC1ock11111111111111111111111111111111" as Address;
    const program = filledAddress(7);
    const instructions = [
      {
        programAddress: program,
        accounts: [
          { address: device, role: AccountRole.READONLY_SIGNER },
          { address: clock, role: AccountRole.WRITABLE },
        ],
      },
      {
        programAddress: filledAddress(8),
        accounts: [{ address: program, role: AccountRole.WRITABLE }],
      },
    ];
    const transaction = { feePayer: payer, instructions };

    expect(getAccountFlags(payer, transaction)).toBe(SIGNER_FLAG | WRITABLE_FLAG);
    expect(getAccountFlags(device, transaction)).toBe(SIGNER_FLAG);
    expect(getAccountFlags(clock, transaction)).toBe(0);
    expect(getAccountFlags(program, transaction)).toBe(0);
    expect(getAccountFlags(device, { feePayer: device, instructions })).toBe(
      SIGNER_FLAG | WRITABLE_FLAG,
    );
  });

  it("keeps an invoked program writable when the upgradeable loader is among the keys", () => {
    const payer = filledAddress(5);
    const program = filledAddress(7);
    const loader = "BPFLoaderUpgradeab1e11111111111111111111111" as Address;
    const instructions = [
      { programAddress: program, accounts: [] },
      {
        programAddress: filledAddress(8),
        accounts: [
          { address: program, role: AccountRole.WRITABLE },
          { address: loader, role: AccountRole.READONLY },
        ],
      },
    ];

    expect(getAccountFlags(program, { feePayer: payer, instructions })).toBe(WRITABLE_FLAG);
  });

  it("refuses instruction data without an empty passkeys argument", () => {
    const programAddress = filledAddress(9);

    expect(() => getInstructionDataPrefix({ programAddress, data: bytes("0708090100") })).toThrow();
    expect(() => getInstructionDataPrefix({ programAddress, data: bytes("00") })).toThrow();
  });
});

describe("signature", () => {
  it("converts a DER signature to raw low S r || s", () => {
    const secret = p256.utils.randomSecretKey();
    const compact = p256.sign(new TextEncoder().encode("message"), secret);
    const low = p256.Signature.fromBytes(compact, "compact");
    const high = new p256.Signature(low.r, CURVE_ORDER - low.s);

    expect(getRawSignature(low.toBytes("der"))).toEqual(compact);
    expect(getRawSignature(high.toBytes("der"))).toEqual(compact);
    expect(hex(getRawSignature(bytes("3006020101020102")))).toBe(
      `${"00".repeat(31)}01${"00".repeat(31)}02`,
    );
  });

  it("refuses malformed DER signatures", () => {
    for (const der of [
      "3006020101020102ff",
      "3006020100020102",
      "3106020101020102",
      "3006020101030102",
      "300702020001020102",
      "3006020181020102",
      "30070201010202007f",
      "3006020101020180",
    ]) {
      expect(() => getRawSignature(bytes(der)), der).toThrow();
    }
  });

  it("compresses an uncompressed public key", () => {
    const secret = p256.utils.randomSecretKey();

    expect(compressPublicKey(p256.getPublicKey(secret, false))).toEqual(
      p256.getPublicKey(secret, true),
    );
  });
});

describe("client vector", () => {
  it("builds the passkey approved withdraw_sol byte for byte and runs it", async () => {
    const svm = setup();
    setTime(svm, VECTOR_TIME);
    const owner = await createKeyPairSignerFromPrivateKeyBytes(new Uint8Array(32).fill(1));
    svm.airdrop(owner.address, lamports(FUNDED_LAMPORTS));
    const secret = await vectorPasskey();
    const publicKey = p256.getPublicKey(secret, true);
    const [account] = await findAccountPda({ owner: owner.address });
    const [vault] = await findVaultPda({ account });
    await send(svm, owner, [
      await getCreateAccountInstructionAsync({
        owner,
        payer: owner,
        devices: [device("Ed25519", [owner.address]), device("Secp256r1", [publicKey])],
        threshold: 1,
      }),
    ]);
    await transferSol(svm, owner, vault, 1_000_000_000n);
    const relayer = await fundedSigner(svm);
    const destination = filledAddress(4);
    const instruction = await getWithdrawSolInstructionAsync({
      account,
      destination,
      amount: AMOUNT,
    });
    const validUntil = VECTOR_TIME + VALIDITY;

    const accounts = getChallengeAccounts(instruction, {
      feePayer: relayer.address,
      instructions: [instruction],
    });
    const challenge = encodeChallenge(
      await getPasskeyChallenge({
        account,
        nonce: 0n,
        validUntil,
        instruction,
        feePayer: relayer.address,
      }),
    );
    const [authenticatorData, clientDataJson] = await assertionData(challenge);
    const message = new Uint8Array([
      ...authenticatorData,
      ...new Uint8Array(await crypto.subtle.digest("SHA-256", clientDataJson)),
    ]);
    const signature = p256.sign(message, secret, { lowS: false, format: "der" });
    const { approval, precompileInstruction } = await getPasskeyApproval(
      { publicKey, authenticatorData, clientDataJson, signature },
      validUntil,
      0,
    );
    const approved = withPasskeyApprovals(instruction, [approval]);

    expect(hex(publicKey)).toBe(
      "0245fad80a02a34e942bd7ee77715d42a6de633a916747f7f076e577a2109792e0",
    );
    expect(account).toBe("HrBsT8Q4bub8jFBVccc4PLCCLDzKcBnUrc6Kw139WoRr");
    expect(accounts.map(({ address, flags }) => [address, flags])).toEqual([
      ["CcG6jJHBxDhy2VmHBCyM2LQVobA4vCUNyaZbefLZEXdH", 0],
      ["CcG6jJHBxDhy2VmHBCyM2LQVobA4vCUNyaZbefLZEXdH", 0],
      ["CcG6jJHBxDhy2VmHBCyM2LQVobA4vCUNyaZbefLZEXdH", 0],
      ["HrBsT8Q4bub8jFBVccc4PLCCLDzKcBnUrc6Kw139WoRr", 2],
      ["AwnL83MbKYfA23LHEXTfWoHLsZ1HJsMHr2Mcgwg4hbV7", 2],
      ["GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq", 2],
      ["11111111111111111111111111111111", 0],
      ["Sysvar1nstructions1111111111111111111111111", 0],
    ]);
    expect(hex(getInstructionDataPrefix(instruction))).toBe("91834a8841892a268096980000000000");
    expect(challenge).toBe("jYC4ulVuNrr67mr1lUuWwc3ssd0oCzJBwYN5QGnDT-c");
    expect(hex(authenticatorData)).toBe(
      "eca1ab56a47b16311220e4d86e60348b492f7cb46895290e176e70359742e41c0100000001",
    );
    expect(new TextDecoder().decode(clientDataJson)).toBe(
      `{"type":"webauthn.get","challenge":"jYC4ulVuNrr67mr1lUuWwc3ssd0oCzJBwYN5QGnDT-c","origin":"https://wallet.example.com","crossOrigin":false}`,
    );
    expect(hex(message)).toBe(
      "eca1ab56a47b16311220e4d86e60348b492f7cb46895290e176e70359742e41c01000000013175013a6aa4db95428fb8ee1caa9f159ca6e4dcaacbae439faf5ed9ed77ab70",
    );
    expect(hex(approved.data)).toBe(
      "91834a8841892a268096980000000000010000008b0000007b2274797065223a22776562617574686e2e676574222c226368616c6c656e6765223a226a594334756c56754e727236376d72316c557557776333737364306f437a4a4277594e3551476e44542d63222c226f726967696e223a2268747470733a2f2f77616c6c65742e6578616d706c652e636f6d222c2263726f73734f726967696e223a66616c73657d0078f1536500000000",
    );
    expect(hex(precompileInstruction.data)).toBe(
      "01001000ffff5000ffff71004500ffff39e294d66560250721e568b8036f0de9383f5b6d5e095f7c97b963b00a5112aa0093c6731cea2061fc91b6767dfe7feeae3123b07a1f6c2275d7626a5e4204b50245fad80a02a34e942bd7ee77715d42a6de633a916747f7f076e577a2109792e0eca1ab56a47b16311220e4d86e60348b492f7cb46895290e176e70359742e41c01000000013175013a6aa4db95428fb8ee1caa9f159ca6e4dcaacbae439faf5ed9ed77ab70",
    );

    await send(svm, relayer, [precompileInstruction, approved]);
    expect(balance(svm, destination)).toBe(AMOUNT);
  });
});
