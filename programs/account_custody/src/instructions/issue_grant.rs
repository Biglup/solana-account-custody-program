//! Issues a grant that lets an agent key spend from an account vault.

use anchor_lang::prelude::*;

use crate::{
    constants::{ACCOUNT_SEED, FORBIDDEN_PROGRAMS, GRANT_SEED, MAX_PROGRAMS, MAX_RECIPIENTS},
    errors::CustodyError,
    state::{is_distinct, CustodyAccount, Grant},
};

/// Terms of a new grant.
#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct IssueGrantParams {
    /// Key allowed to spend under the grant.
    pub grantee: Pubkey,
    /// Mint of the granted SPL token, or `None` for SOL.
    pub mint: Option<Pubkey>,
    /// Maximum amount a single spend can move.
    pub per_call_cap: u64,
    /// Total amount the grant allows to spend.
    pub cap: u64,
    /// Unix timestamp after which the grant can no longer be spent.
    pub expires_at: i64,
    /// Allowed recipients. Empty allows any recipient.
    pub recipients: Vec<Pubkey>,
    /// Programs the grantee may call with the grant vault as signer. Empty
    /// makes a transfer grant, which allows no calls.
    pub programs: Vec<Pubkey>,
}

/// Accounts of the `issue_grant` instruction.
#[derive(Accounts)]
pub struct IssueGrant<'info> {
    /// A device of the account.
    pub device: Signer<'info>,
    /// Pays the rent of the new grant. May differ from the device.
    #[account(mut)]
    pub payer: Signer<'info>,
    /// The account the grant spends from.
    #[account(
        mut,
        seeds = [ACCOUNT_SEED, account.owner.as_ref()],
        bump = account.bump,
        constraint = account.is_device(&device.key()) @ CustodyError::NotDevice
    )]
    pub account: Account<'info, CustodyAccount>,
    /// The new grant, at the account's next grant id.
    #[account(
        init,
        payer = payer,
        space = 8 + Grant::INIT_SPACE,
        seeds = [GRANT_SEED, account.key().as_ref(), &account.next_grant_id.to_le_bytes()],
        bump
    )]
    pub grant: Account<'info, Grant>,
    /// System program, used to create the grant.
    pub system_program: Program<'info, System>,
}

/// Creates the grant under the current generation with its full cap remaining.
///
/// The per call cap must be greater than zero and at most the cap, the expiry
/// in the future and the recipients at most [`MAX_RECIPIENTS`] distinct keys.
/// The programs must be at most [`MAX_PROGRAMS`] distinct keys, none of them
/// in [`FORBIDDEN_PROGRAMS`], and only a token grant may list any.
pub fn handle_issue_grant(ctx: Context<IssueGrant>, params: IssueGrantParams) -> Result<()> {
    require!(
        params.per_call_cap > 0 && params.per_call_cap <= params.cap,
        CustodyError::InvalidCap
    );
    require!(
        params.expires_at > Clock::get()?.unix_timestamp,
        CustodyError::InvalidExpiry
    );
    require!(
        params.recipients.len() <= MAX_RECIPIENTS,
        CustodyError::TooManyRecipients
    );
    require!(
        is_distinct(&params.recipients),
        CustodyError::DuplicateRecipient
    );
    require!(
        params.programs.len() <= MAX_PROGRAMS,
        CustodyError::TooManyPrograms
    );
    require!(
        is_distinct(&params.programs),
        CustodyError::DuplicateProgram
    );
    require!(
        params.programs.is_empty() || params.mint.is_some(),
        CustodyError::CallsNeedTokenGrant
    );
    require!(
        params
            .programs
            .iter()
            .all(|program| !FORBIDDEN_PROGRAMS.contains(program)),
        CustodyError::ForbiddenProgram
    );

    let account = &mut ctx.accounts.account;
    ctx.accounts.grant.set_inner(Grant {
        account: account.key(),
        id: account.next_grant_id,
        grantee: params.grantee,
        generation: account.generation,
        mint: params.mint,
        per_call_cap: params.per_call_cap,
        remaining: params.cap,
        expires_at: params.expires_at,
        recipients: params.recipients,
        programs: params.programs,
        bump: ctx.bumps.grant,
    });
    account.next_grant_id = account
        .next_grant_id
        .checked_add(1)
        .ok_or(CustodyError::Overflow)?;

    Ok(())
}
