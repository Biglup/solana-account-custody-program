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

//! Seeds and rates of the test exchange.

use anchor_lang::prelude::*;

/// Seed of the pool PDA, the authority of every pool token account.
pub const POOL_SEED: &[u8] = b"pool";

/// Seed prefix of a position PDA, followed by the owner key and the mint key.
pub const POSITION_SEED: &[u8] = b"position";

/// Units of the output mint paid per unit of the input mint by a swap.
pub const RATE: u64 = 2;

/// Factor by which `take_more` multiplies the requested amount.
pub const OVERCHARGE: u64 = 2;

/// Address of the account custody program, the only target of `reenter`.
pub const CUSTODY_PROGRAM_ID: Pubkey = pubkey!("CcG6jJHBxDhy2VmHBCyM2LQVobA4vCUNyaZbefLZEXdH");
