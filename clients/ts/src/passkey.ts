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
 * Passkey approvals built from WebAuthn assertions.
 *
 * A passkey approves an instruction with an assertion over its challenge.
 * The approved instruction carries the approval in its `passkeys`
 * argument, and a secp256r1 instruction of the same transaction verifies
 * the assertion's signature by the passkey's compressed public key.
 *
 * @module
 */

import {
  address,
  getArrayEncoder,
  getU16Encoder,
  type Address,
  type Instruction,
  type InstructionWithData,
  type ReadonlyUint8Array,
} from "@solana/kit";
import { concatBytes, sha256 } from "./bytes.js";
import { getInstructionDataPrefix } from "./challenge.js";
import { getPasskeyApprovalEncoder, type PasskeyApprovalArgs } from "./generated/index.js";

/** Address of the secp256r1 signature verification precompile. */
export const SECP256R1_PROGRAM_ADDRESS: Address = address(
  "Secp256r1SigVerify1111111111111111111111111",
);

/** Length of a passkey device key, a compressed P-256 public key. */
export const PASSKEY_KEY_LEN = 33;

/** Length of a raw secp256r1 signature, `r || s`. */
const SIGNATURE_LEN = 64;

/** Length of one of the two integers of a signature. */
const SCALAR_LEN = 32;

/** Instruction index that names the secp256r1 instruction itself. */
const OWN_INSTRUCTION = 0xffff;

/** Offset of the signature in the data of a secp256r1 instruction. */
const SIGNATURE_OFFSET = 16;

/** Offset of the public key in the data of a secp256r1 instruction. */
const KEY_OFFSET = SIGNATURE_OFFSET + SIGNATURE_LEN;

/** Offset of the message in the data of a secp256r1 instruction. */
const MESSAGE_OFFSET = KEY_OFFSET + PASSKEY_KEY_LEN;

/** Order of the P-256 curve. */
const CURVE_ORDER = 0xffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551n;

/**
 * A WebAuthn assertion of a passkey. The authenticator data, client data
 * JSON and signature come from `navigator.credentials.get`; the public key
 * does not, it is the one recorded when the passkey was registered.
 */
export type PasskeyAssertion = {
  /** Compressed public key of the passkey, the device key, from its registration. */
  publicKey: ReadonlyUint8Array;
  /** Authenticator data of the assertion. */
  authenticatorData: ReadonlyUint8Array;
  /** Client data JSON of the assertion, exactly as signed. */
  clientDataJson: ReadonlyUint8Array;
  /** Signature of the assertion, an ASN.1 DER sequence of two integers. */
  signature: ReadonlyUint8Array;
};

/** A passkey approval and the secp256r1 instruction that verifies it. */
export type PasskeyApprovalWithPrecompile = {
  /** The approval, carried by the approved instruction. */
  approval: PasskeyApprovalArgs;
  /** The secp256r1 instruction, to place at the approval's precompile index. */
  precompileInstruction: Instruction & InstructionWithData<Uint8Array>;
};

/** Returns `value` as a 32 byte big endian integer. */
function toScalarBytes(value: bigint): Uint8Array {
  return Uint8Array.from({ length: SCALAR_LEN }, (_, index) =>
    Number((value >> BigInt(8 * (SCALAR_LEN - 1 - index))) & 0xffn),
  );
}

/**
 * Reads the DER integer at `offset` of `der` and returns its value and the
 * offset after it. Throws on anything but a minimally encoded positive
 * integer below the curve order.
 */
function readInteger(der: ReadonlyUint8Array, offset: number): [bigint, number] {
  const length = der[offset + 1] ?? 0;
  const end = offset + 2 + length;
  if (der[offset] !== 0x02 || length === 0 || length > SCALAR_LEN + 1 || end > der.length) {
    throw new Error("Invalid DER signature integer");
  }
  const first = der[offset + 2] ?? 0;
  const second = der[offset + 3] ?? 0;
  if (first >= 0x80 || (first === 0x00 && length > 1 && second < 0x80)) {
    throw new Error("Invalid DER signature integer");
  }
  const value = der
    .subarray(offset + 2, end)
    .reduce((total, byte) => (total << 8n) | BigInt(byte), 0n);
  if (value === 0n || value >= CURVE_ORDER) {
    throw new Error("Invalid DER signature integer");
  }
  return [value, end];
}

/**
 * Returns the raw 64 byte signature `r || s` of a WebAuthn ES256
 * signature, an ASN.1 DER sequence of two integers.
 *
 * The secp256r1 precompile needs `s` in the lower half of the curve order
 * `n`, so a higher `s` is replaced with `n - s`.
 */
export function getRawSignature(der: ReadonlyUint8Array): Uint8Array {
  if (der[0] !== 0x30 || der[1] !== der.length - 2) {
    throw new Error("Invalid DER signature");
  }
  const [r, sOffset] = readInteger(der, 2);
  const [s, end] = readInteger(der, sOffset);
  if (end !== der.length) {
    throw new Error("Invalid DER signature");
  }
  const lowS = s > CURVE_ORDER / 2n ? CURVE_ORDER - s : s;
  return concatBytes([toScalarBytes(r), toScalarBytes(lowS)]);
}

/**
 * Returns the compressed form of an uncompressed P-256 public key, the 65
 * bytes `0x04 || x || y` that end a passkey's SPKI public key.
 */
export function compressPublicKey(uncompressed: ReadonlyUint8Array): Uint8Array {
  if (uncompressed.length !== 1 + 2 * SCALAR_LEN || uncompressed[0] !== 0x04) {
    throw new Error("Invalid uncompressed P-256 public key");
  }
  const prefix = 0x02 | ((uncompressed[2 * SCALAR_LEN] ?? 0) & 1);
  return concatBytes([Uint8Array.of(prefix), uncompressed.subarray(1, 1 + SCALAR_LEN)]);
}

/**
 * Builds a secp256r1 instruction, with no accounts, that verifies the raw
 * `signature` of `message` by the compressed `publicKey`.
 *
 * Every instruction index of its offsets is `u16::MAX`, which names the
 * instruction itself, so it stays valid wherever it moves in the
 * transaction.
 */
export function getSecp256r1Instruction(input: {
  /** Compressed P-256 public key. */
  publicKey: ReadonlyUint8Array;
  /** Raw low S signature, `r || s`. */
  signature: ReadonlyUint8Array;
  /** Signed message. */
  message: ReadonlyUint8Array;
}): Instruction & InstructionWithData<Uint8Array> {
  if (input.publicKey.length !== PASSKEY_KEY_LEN || input.signature.length !== SIGNATURE_LEN) {
    throw new Error("Invalid secp256r1 public key or signature length");
  }
  const offsets = [
    SIGNATURE_OFFSET,
    OWN_INSTRUCTION,
    KEY_OFFSET,
    OWN_INSTRUCTION,
    MESSAGE_OFFSET,
    input.message.length,
    OWN_INSTRUCTION,
  ].map((value) => getU16Encoder().encode(value));
  return {
    programAddress: SECP256R1_PROGRAM_ADDRESS,
    data: concatBytes([
      Uint8Array.of(1, 0),
      ...offsets,
      input.signature,
      input.publicKey,
      input.message,
    ]),
  };
}

/**
 * Returns the passkey approval of `assertion`, valid until `validUntil`,
 * and the secp256r1 instruction that verifies it, to be placed at
 * `precompileIndex` in the transaction.
 *
 * The verified message is the authenticator data followed by the SHA-256
 * of the client data, exactly the bytes the passkey signed.
 */
export async function getPasskeyApproval(
  assertion: PasskeyAssertion,
  validUntil: bigint,
  precompileIndex: number,
): Promise<PasskeyApprovalWithPrecompile> {
  const message = concatBytes([
    assertion.authenticatorData,
    await sha256(assertion.clientDataJson),
  ]);
  return {
    approval: { clientDataJson: assertion.clientDataJson, precompileIndex, validUntil },
    precompileInstruction: getSecp256r1Instruction({
      publicKey: assertion.publicKey,
      signature: getRawSignature(assertion.signature),
      message,
    }),
  };
}

/**
 * Returns `instruction`, built with an empty `passkeys` argument, carrying
 * `approvals` instead.
 *
 * Throws when the data does not end with an empty `passkeys` argument.
 */
export function withPasskeyApprovals<TInstruction extends InstructionWithData<ReadonlyUint8Array>>(
  instruction: TInstruction,
  approvals: PasskeyApprovalArgs[],
): TInstruction {
  return Object.freeze({
    ...instruction,
    data: concatBytes([
      getInstructionDataPrefix(instruction),
      getArrayEncoder(getPasskeyApprovalEncoder()).encode(approvals),
    ]),
  });
}
