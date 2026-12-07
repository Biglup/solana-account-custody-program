//! Hostile calls into another program carrying the user signature.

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
    invoke_forwarded(CUSTODY_PROGRAM_ID, ctx.remaining_accounts, data)
}

/// Accounts of the `forward` instruction.
///
/// The remaining accounts are forwarded in order to the program, keeping
/// their signer and writable flags.
#[derive(Accounts)]
pub struct Forward<'info> {
    /// CHECK: Any executable program, as a router would call.
    #[account(executable)]
    pub program: UncheckedAccount<'info>,
}

/// Calls the program with `data` and the remaining accounts.
pub fn handle_forward(ctx: Context<Forward>, data: Vec<u8>) -> Result<()> {
    invoke_forwarded(ctx.accounts.program.key(), ctx.remaining_accounts, data)
}

/// Calls `program` with `data` and `accounts`, in order and with their
/// signer and writable flags.
fn invoke_forwarded(program: Pubkey, accounts: &[AccountInfo], data: Vec<u8>) -> Result<()> {
    let metas = accounts
        .iter()
        .map(|info| AccountMeta {
            pubkey: info.key(),
            is_signer: info.is_signer,
            is_writable: info.is_writable,
        })
        .collect();
    let ix = Instruction {
        program_id: program,
        accounts: metas,
        data,
    };
    invoke(&ix, accounts).map_err(Into::into)
}
