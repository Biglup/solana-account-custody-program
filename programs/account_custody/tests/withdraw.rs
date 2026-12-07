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

//! Tests for withdrawing SOL, SPL Token and Token-2022 tokens from an account vault.

mod common;

use account_custody::CustodyError;
use anchor_lang::{error::ErrorCode, prelude::Pubkey};
use common::*;
use solana_signer::Signer;
use solana_transaction_error::TransactionError;
use spl_transfer_hook_interface::error::TransferHookError;
use test_hook::HookError;

/// Lamports deposited to the vault before each SOL withdrawal.
const DEPOSIT_LAMPORTS: u64 = 1_000_000_000;

/// Tokens deposited to the vault before each token withdrawal.
const DEPOSIT_TOKENS: u64 = 500;

/// Transfer fee of the transfer fee mints, one percent.
const FEE_BASIS_POINTS: u16 = 100;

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
        &TOKEN_PROGRAM_ID,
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
        ed25519_devices(&[fixture.owner.pubkey()]),
        1,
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
        &TOKEN_PROGRAM_ID,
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
        &TOKEN_PROGRAM_ID,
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
        &TOKEN_PROGRAM_ID,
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
        &TOKEN_PROGRAM_ID,
        DEPOSIT_TOKENS,
    );

    assert_anchor_error(
        send(&mut svm, &[ix], &fixture.owner, &[]),
        ErrorCode::ConstraintTokenOwner,
    );
    assert_eq!(token_balance(&svm, &other_vault_ata), DEPOSIT_TOKENS);
}

#[test]
fn withdraws_token_2022() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let (mint, vault_ata) = deposit_token_2022(&mut svm, &fixture.vault, DEPOSIT_TOKENS);
    let destination = create_ata(&mut svm, &fixture.owner, &mint, &Pubkey::new_unique());
    let ix = withdraw_token_ix(
        &fixture.owner.pubkey(),
        &fixture.address,
        &mint,
        &vault_ata,
        &destination,
        &TOKEN_2022_PROGRAM_ID,
        200,
    );

    send(&mut svm, &[ix], &fixture.owner, &[]).expect("withdraw_token failed");

    assert_eq!(token_balance(&svm, &vault_ata), 300);
    assert_eq!(token_balance(&svm, &destination), 200);
}

#[test]
fn withdraws_transfer_fee_token_less_fee() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let fee = MintExtension::TransferFee {
        basis_points: FEE_BASIS_POINTS,
        maximum_fee: u64::MAX,
    };
    let (mint, vault_ata) = deposit_extension_tokens(&mut svm, &fixture.vault, fee, DEPOSIT_TOKENS);
    let destination = create_ata(&mut svm, &fixture.owner, &mint, &Pubkey::new_unique());
    let ix = withdraw_token_ix(
        &fixture.owner.pubkey(),
        &fixture.address,
        &mint,
        &vault_ata,
        &destination,
        &TOKEN_2022_PROGRAM_ID,
        200,
    );

    send(&mut svm, &[ix], &fixture.owner, &[]).expect("withdraw_token failed");

    assert_eq!(token_balance(&svm, &vault_ata), 300);
    assert_eq!(token_balance(&svm, &destination), 198);
}

#[test]
fn withdraws_through_accepting_transfer_hook() {
    let mut svm = setup_with_test_hook();
    let fixture = account_with_two_devices(&mut svm);
    let (mint, vault_ata) =
        deposit_hooked_tokens(&mut svm, &fixture.vault, HookMode::Count, DEPOSIT_TOKENS);
    let destination = create_ata(&mut svm, &fixture.owner, &mint, &Pubkey::new_unique());
    let ix = withdraw_token_ix(
        &fixture.owner.pubkey(),
        &fixture.address,
        &mint,
        &vault_ata,
        &destination,
        &TOKEN_2022_PROGRAM_ID,
        200,
    );

    send(
        &mut svm,
        &[with_hook_accounts(ix, &mint)],
        &fixture.owner,
        &[],
    )
    .expect("withdraw_token failed");

    assert_eq!(token_balance(&svm, &vault_ata), 300);
    assert_eq!(token_balance(&svm, &destination), 200);
    let counter = hook_counter(&svm, &mint);
    assert_eq!(counter.transfers, 1);
    assert_eq!(counter.amount, 200);
}

#[test]
fn rejecting_transfer_hook_blocks_withdrawal() {
    let mut svm = setup_with_test_hook();
    let fixture = account_with_two_devices(&mut svm);
    let (mint, vault_ata) =
        deposit_hooked_tokens(&mut svm, &fixture.vault, HookMode::Reject, DEPOSIT_TOKENS);
    let destination = create_ata(&mut svm, &fixture.owner, &mint, &Pubkey::new_unique());
    let ix = withdraw_token_ix(
        &fixture.owner.pubkey(),
        &fixture.address,
        &mint,
        &vault_ata,
        &destination,
        &TOKEN_2022_PROGRAM_ID,
        200,
    );

    assert_hook_error(
        send(
            &mut svm,
            &[with_hook_accounts(ix, &mint)],
            &fixture.owner,
            &[],
        ),
        HookError::Rejected,
    );
    assert_eq!(token_balance(&svm, &vault_ata), DEPOSIT_TOKENS);
    assert_eq!(token_balance(&svm, &destination), 0);
}

#[test]
fn rejects_hooked_withdrawal_without_hook_accounts() {
    let mut svm = setup_with_test_hook();
    let fixture = account_with_two_devices(&mut svm);
    let (mint, vault_ata) =
        deposit_hooked_tokens(&mut svm, &fixture.vault, HookMode::Count, DEPOSIT_TOKENS);
    let destination = create_ata(&mut svm, &fixture.owner, &mint, &Pubkey::new_unique());
    let ix = withdraw_token_ix(
        &fixture.owner.pubkey(),
        &fixture.address,
        &mint,
        &vault_ata,
        &destination,
        &TOKEN_2022_PROGRAM_ID,
        200,
    );

    assert_transfer_hook_error(
        send(&mut svm, &[ix], &fixture.owner, &[]),
        TransferHookError::IncorrectAccount,
    );
    assert_eq!(token_balance(&svm, &vault_ata), DEPOSIT_TOKENS);
    assert_eq!(token_balance(&svm, &destination), 0);
    assert_eq!(hook_counter(&svm, &mint).transfers, 0);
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
