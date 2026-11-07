//! Tests for withdrawing SOL and SPL tokens from an account vault.

mod common;

use account_custody::CustodyError;
use anchor_lang::{error::ErrorCode, prelude::Pubkey};
use common::*;
use solana_signer::Signer;
use solana_transaction_error::TransactionError;

/// Lamports deposited to the vault before each SOL withdrawal.
const DEPOSIT_LAMPORTS: u64 = 1_000_000_000;

/// Tokens deposited to the vault before each token withdrawal.
const DEPOSIT_TOKENS: u64 = 500;

#[test]
fn second_device_withdraws_sol() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let depositor = funded_keypair(&mut svm);
    transfer_sol(&mut svm, &depositor, &fixture.vault, DEPOSIT_LAMPORTS);
    let destination = Pubkey::new_unique();
    let ix = withdraw_sol_ix(
        &fixture.second_device.pubkey(),
        &fixture.address,
        &destination,
        400_000_000,
    );

    send(&mut svm, &[ix], &fixture.second_device, &[]).expect("withdraw_sol failed");

    assert_eq!(balance(&svm, &fixture.vault), 600_000_000);
    assert_eq!(balance(&svm, &destination), 400_000_000);
}

#[test]
fn second_device_withdraws_tokens() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let (mint, vault_ata) = deposit_tokens(&mut svm, &fixture.vault, DEPOSIT_TOKENS);
    let destination = create_ata(&mut svm, &fixture.owner, &mint, &Pubkey::new_unique());
    let ix = withdraw_token_ix(
        &fixture.second_device.pubkey(),
        &fixture.address,
        &mint,
        &vault_ata,
        &destination,
        200,
    );

    send(&mut svm, &[ix], &fixture.second_device, &[]).expect("withdraw_token failed");

    assert_eq!(token_balance(&svm, &vault_ata), 300);
    assert_eq!(token_balance(&svm, &destination), 200);
}

#[test]
fn removed_device_cannot_withdraw() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let depositor = funded_keypair(&mut svm);
    transfer_sol(&mut svm, &depositor, &fixture.vault, DEPOSIT_LAMPORTS);
    let ix = set_devices_ix(
        &fixture.owner.pubkey(),
        &fixture.address,
        vec![fixture.owner.pubkey()],
    );
    send(&mut svm, &[ix], &fixture.owner, &[]).expect("set_devices failed");
    let ix = withdraw_sol_ix(
        &fixture.second_device.pubkey(),
        &fixture.address,
        &fixture.second_device.pubkey(),
        DEPOSIT_LAMPORTS,
    );

    assert_custody_error(
        send(&mut svm, &[ix], &fixture.second_device, &[]),
        CustodyError::NotDevice,
    );
    assert_eq!(balance(&svm, &fixture.vault), DEPOSIT_LAMPORTS);
}

#[test]
fn rejects_stranger_sol_withdrawal() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let stranger = funded_keypair(&mut svm);
    transfer_sol(&mut svm, &stranger, &fixture.vault, DEPOSIT_LAMPORTS);
    let ix = withdraw_sol_ix(
        &stranger.pubkey(),
        &fixture.address,
        &stranger.pubkey(),
        DEPOSIT_LAMPORTS,
    );

    assert_custody_error(
        send(&mut svm, &[ix], &stranger, &[]),
        CustodyError::NotDevice,
    );
}

#[test]
fn rejects_stranger_token_withdrawal() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let (mint, vault_ata) = deposit_tokens(&mut svm, &fixture.vault, DEPOSIT_TOKENS);
    let stranger = funded_keypair(&mut svm);
    let destination = create_ata(&mut svm, &stranger, &mint, &stranger.pubkey());
    let ix = withdraw_token_ix(
        &stranger.pubkey(),
        &fixture.address,
        &mint,
        &vault_ata,
        &destination,
        DEPOSIT_TOKENS,
    );

    assert_custody_error(
        send(&mut svm, &[ix], &stranger, &[]),
        CustodyError::NotDevice,
    );
    assert_eq!(token_balance(&svm, &vault_ata), DEPOSIT_TOKENS);
}

#[test]
fn rejects_mint_not_matching_vault_token_account() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let (_, vault_ata) = deposit_tokens(&mut svm, &fixture.vault, DEPOSIT_TOKENS);
    let (other_mint, _) = deposit_tokens(&mut svm, &fixture.vault, DEPOSIT_TOKENS);
    let destination = create_ata(&mut svm, &fixture.owner, &other_mint, &Pubkey::new_unique());
    let ix = withdraw_token_ix(
        &fixture.owner.pubkey(),
        &fixture.address,
        &other_mint,
        &vault_ata,
        &destination,
        DEPOSIT_TOKENS,
    );

    assert_anchor_error(
        send(&mut svm, &[ix], &fixture.owner, &[]),
        ErrorCode::ConstraintAssociated,
    );
    assert_eq!(token_balance(&svm, &vault_ata), DEPOSIT_TOKENS);
}

#[test]
fn rejects_destination_of_another_mint() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let (mint, vault_ata) = deposit_tokens(&mut svm, &fixture.vault, DEPOSIT_TOKENS);
    let (other_mint, _) = deposit_tokens(&mut svm, &fixture.vault, DEPOSIT_TOKENS);
    let destination = create_ata(&mut svm, &fixture.owner, &other_mint, &Pubkey::new_unique());
    let ix = withdraw_token_ix(
        &fixture.owner.pubkey(),
        &fixture.address,
        &mint,
        &vault_ata,
        &destination,
        DEPOSIT_TOKENS,
    );

    assert_custody_error(
        send(&mut svm, &[ix], &fixture.owner, &[]),
        CustodyError::WrongMint,
    );
}

#[test]
fn rejects_another_accounts_vault_token_account() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let other = account_with_two_devices(&mut svm);
    let (mint, other_vault_ata) = deposit_tokens(&mut svm, &other.vault, DEPOSIT_TOKENS);
    let destination = create_ata(&mut svm, &fixture.owner, &mint, &fixture.owner.pubkey());
    let ix = withdraw_token_ix(
        &fixture.owner.pubkey(),
        &fixture.address,
        &mint,
        &other_vault_ata,
        &destination,
        DEPOSIT_TOKENS,
    );

    assert_anchor_error(
        send(&mut svm, &[ix], &fixture.owner, &[]),
        ErrorCode::ConstraintTokenOwner,
    );
    assert_eq!(token_balance(&svm, &other_vault_ata), DEPOSIT_TOKENS);
}

#[test]
fn rejects_token_2022_mint() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let (mint, vault_ata) = deposit_token_2022(&mut svm, &fixture.vault, DEPOSIT_TOKENS);
    let destination = create_ata_2022(&mut svm, &fixture.owner, &mint, &fixture.owner.pubkey());
    let ix = withdraw_token_ix(
        &fixture.owner.pubkey(),
        &fixture.address,
        &mint,
        &vault_ata,
        &destination,
        DEPOSIT_TOKENS,
    );

    assert_anchor_error(
        send(&mut svm, &[ix], &fixture.owner, &[]),
        ErrorCode::AccountOwnedByWrongProgram,
    );
    assert_eq!(token_balance(&svm, &vault_ata), DEPOSIT_TOKENS);
    assert_eq!(token_balance(&svm, &destination), 0);
}

#[test]
fn withdraws_whole_vault_balance() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let depositor = funded_keypair(&mut svm);
    transfer_sol(&mut svm, &depositor, &fixture.vault, DEPOSIT_LAMPORTS);
    let destination = Pubkey::new_unique();
    let ix = withdraw_sol_ix(
        &fixture.owner.pubkey(),
        &fixture.address,
        &destination,
        DEPOSIT_LAMPORTS,
    );

    send(&mut svm, &[ix], &fixture.owner, &[]).expect("withdraw_sol failed");

    assert_eq!(balance(&svm, &fixture.vault), 0);
    assert_eq!(balance(&svm, &destination), DEPOSIT_LAMPORTS);
}

#[test]
fn rejects_withdrawal_leaving_vault_below_rent_exemption() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let depositor = funded_keypair(&mut svm);
    transfer_sol(&mut svm, &depositor, &fixture.vault, DEPOSIT_LAMPORTS);
    let ix = withdraw_sol_ix(
        &fixture.owner.pubkey(),
        &fixture.address,
        &fixture.owner.pubkey(),
        DEPOSIT_LAMPORTS - 1,
    );
    let account_index = account_index(
        std::slice::from_ref(&ix),
        &fixture.owner.pubkey(),
        &fixture.vault,
    );

    assert_transaction_error(
        send(&mut svm, &[ix], &fixture.owner, &[]),
        TransactionError::InsufficientFundsForRent { account_index },
    );
    assert_eq!(balance(&svm, &fixture.vault), DEPOSIT_LAMPORTS);
}

#[test]
fn rejects_withdrawal_below_rent_exemption_to_new_address() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let depositor = funded_keypair(&mut svm);
    transfer_sol(&mut svm, &depositor, &fixture.vault, DEPOSIT_LAMPORTS);
    let destination = Pubkey::new_unique();
    let amount = svm.minimum_balance_for_rent_exemption(0) - 1;
    let ix = withdraw_sol_ix(
        &fixture.owner.pubkey(),
        &fixture.address,
        &destination,
        amount,
    );
    let account_index = account_index(
        std::slice::from_ref(&ix),
        &fixture.owner.pubkey(),
        &destination,
    );

    assert_transaction_error(
        send(&mut svm, &[ix], &fixture.owner, &[]),
        TransactionError::InsufficientFundsForRent { account_index },
    );
    assert_eq!(balance(&svm, &destination), 0);
    assert_eq!(balance(&svm, &fixture.vault), DEPOSIT_LAMPORTS);
}
