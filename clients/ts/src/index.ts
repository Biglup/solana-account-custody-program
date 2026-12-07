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
 * Client of the account custody program.
 *
 * The instruction builders, account decoders, PDA helpers, types and error
 * codes are generated from the program's Anchor IDL with Codama. The
 * passkey helpers compute the challenge exactly as the program does and
 * build approvals and their secp256r1 instructions from WebAuthn
 * assertions.
 *
 * @module
 */

export * from "./calls.js";
export * from "./challenge.js";
export * from "./generated/index.js";
export * from "./lookupTable.js";
export * from "./passkey.js";
