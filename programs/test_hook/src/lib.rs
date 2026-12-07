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

//! A test only transfer hook. It exists solely so the account custody tests
//! have a Token-2022 transfer hook to trigger, and must never be deployed.
//!
//! Each mint that names it gets a validation account listing the mint's
//! counter as an extra account. Every transfer of the mint calls `execute`,
//! which counts the transfer or refuses it. A hostile mode also lists the
//! transfer authority as a signer and writable, and tries to take lamports
//! from it, to show that a hook never holds the authority's signature.

pub mod constants;
pub mod errors;
pub mod instructions;
pub mod state;

use anchor_lang::prelude::*;
use spl_discriminator::SplDiscriminate;
use spl_transfer_hook_interface::instruction::ExecuteInstruction;

pub use constants::*;
pub use errors::*;
pub use instructions::*;
pub use state::*;

declare_id!("FKEh96MigG42LQ3GcWjenF7sWEP8B614TtqtXnkwQeQ8");

/// Instruction handlers of the test transfer hook.
#[program]
pub mod test_hook {
    use super::*;

    /// Creates the validation account and the counter of the mint, and
    /// sets what the hook does with each transfer of the mint to `mode`.
    pub fn initialize(ctx: Context<Initialize>, mode: HookMode) -> Result<()> {
        instructions::initialize::handle_initialize(ctx, mode)
    }

    /// Called by Token-2022 on every transfer of the mint. Counts the
    /// transfer of `amount`, refuses it, or tries to take `amount`
    /// lamports from the transfer authority.
    #[instruction(discriminator = ExecuteInstruction::SPL_DISCRIMINATOR_SLICE)]
    pub fn execute<'info>(ctx: Context<'info, Execute<'info>>, amount: u64) -> Result<()> {
        instructions::execute::handle_execute(ctx, amount)
    }
}
