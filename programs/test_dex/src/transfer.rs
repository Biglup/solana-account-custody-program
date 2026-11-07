//! Token transfers made by the test exchange.

use anchor_lang::prelude::*;
use anchor_spl::token_interface::{self, Mint, TokenAccount, TokenInterface, TransferChecked};

/// Transfers `amount` tokens of `mint` from `from` to `to`, authorized by
/// `authority` and signed with `signer` when the authority is a PDA.
pub fn transfer<'info>(
    token_program: &Interface<'info, TokenInterface>,
    mint: &InterfaceAccount<'info, Mint>,
    from: &InterfaceAccount<'info, TokenAccount>,
    to: &InterfaceAccount<'info, TokenAccount>,
    authority: &impl ToAccountInfo<'info>,
    signer: &[&[&[u8]]],
    amount: u64,
) -> Result<()> {
    let accounts = TransferChecked {
        from: from.to_account_info(),
        mint: mint.to_account_info(),
        to: to.to_account_info(),
        authority: authority.to_account_info(),
    };
    let cpi = CpiContext::new_with_signer(token_program.key(), accounts, signer);
    token_interface::transfer_checked(cpi, amount, mint.decimals)
}
