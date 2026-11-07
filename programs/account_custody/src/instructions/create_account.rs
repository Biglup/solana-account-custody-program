//! Creates a user's account and fixes its vault address.

use anchor_lang::prelude::*;

use crate::{
    constants::{ACCOUNT_SEED, MAX_DEVICES, VAULT_SEED},
    errors::CustodyError,
    state::CustodyAccount,
};

/// Accounts of the `create_account` instruction.
#[derive(Accounts)]
pub struct CreateAccount<'info> {
    /// Key the account is derived from. Must be one of the devices.
    pub owner: Signer<'info>,
    /// Pays the rent of the new account. May differ from the owner.
    #[account(mut)]
    pub payer: Signer<'info>,
    /// The new account.
    #[account(
        init,
        payer = payer,
        space = 8 + CustodyAccount::INIT_SPACE,
        seeds = [ACCOUNT_SEED, owner.key().as_ref()],
        bump
    )]
    pub account: Account<'info, CustodyAccount>,
    /// System program, used to create the account.
    pub system_program: Program<'info, System>,
}

/// Initializes the account with `devices`, generation 0 and no grants issued.
///
/// The device list must hold 1 to 8 distinct keys and include the owner.
pub fn handle_create_account(ctx: Context<CreateAccount>, devices: Vec<Pubkey>) -> Result<()> {
    validate_devices(&devices)?;
    require!(
        devices.contains(&ctx.accounts.owner.key()),
        CustodyError::OwnerNotDevice
    );

    let account_key = ctx.accounts.account.key();
    let (_, vault_bump) =
        Pubkey::find_program_address(&[VAULT_SEED, account_key.as_ref()], ctx.program_id);

    ctx.accounts.account.set_inner(CustodyAccount {
        owner: ctx.accounts.owner.key(),
        devices,
        generation: 0,
        next_grant_id: 0,
        bump: ctx.bumps.account,
        vault_bump,
    });

    Ok(())
}

/// Checks that `devices` holds 1 to 8 distinct keys.
pub fn validate_devices(devices: &[Pubkey]) -> Result<()> {
    require!(!devices.is_empty(), CustodyError::NoDevices);
    require!(devices.len() <= MAX_DEVICES, CustodyError::TooManyDevices);

    for (index, device) in devices.iter().enumerate() {
        require!(
            !devices[index + 1..].contains(device),
            CustodyError::DuplicateDevice
        );
    }

    Ok(())
}
