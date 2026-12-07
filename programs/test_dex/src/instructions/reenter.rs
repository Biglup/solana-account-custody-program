//! Hostile call back into the account custody program.

use anchor_lang::{
    prelude::*,
    solana_program::{
        instruction::{AccountMeta, Instruction},
        program::invoke,
    },
};

use crate::constants::CUSTODY_PROGRAM_ID;

/// Accounts of the `reenter` instruction.
///
/// The remaining accounts are forwarded in order to the account custody
/// program, keeping their signer and writable flags.
#[derive(Accounts)]
pub struct Reenter<'info> {
    /// Signer whose signature is carried into the call.
    pub user: Signer<'info>,
    /// CHECK: The account custody program, verified by its address.
    #[account(address = CUSTODY_PROGRAM_ID, executable)]
    pub custody_program: UncheckedAccount<'info>,
}

/// Calls the account custody program with `data` and the remaining accounts.
pub fn handle_reenter(ctx: Context<Reenter>, data: Vec<u8>) -> Result<()> {
    let accounts = ctx
        .remaining_accounts
        .iter()
        .map(|info| AccountMeta {
            pubkey: info.key(),
            is_signer: info.is_signer,
            is_writable: info.is_writable,
        })
        .collect();
    let ix = Instruction {
        program_id: CUSTODY_PROGRAM_ID,
        accounts,
        data,
    };
    invoke(&ix, ctx.remaining_accounts).map_err(Into::into)
}
