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

//! Tests for creating an account.

mod common;

use account_custody::{CustodyAccount, CustodyError, Device, MAX_DEVICES};
use anchor_lang::{prelude::Pubkey, solana_program::instruction::error::InstructionError};
use common::*;
use solana_keypair::Keypair;
use solana_signer::Signer;
use solana_transaction_error::TransactionError;

#[test]
fn creates_account_paid_by_owner() {
    let mut svm = setup();
    let owner = funded_keypair(&mut svm);
    let second_device = Pubkey::new_unique();
    let devices = ed25519_devices(&[owner.pubkey(), second_device]);

    let address = create_account(&mut svm, &owner, devices.clone(), 1);

    let account: CustodyAccount = fetch(&svm, &address);
    let (_, bump) = account_pda(&owner.pubkey());
    let (_, vault_bump) = vault_pda(&address);
    assert_eq!(account.owner, owner.pubkey());
    assert_eq!(account.devices, devices);
    assert_eq!(account.generation, 0);
    assert_eq!(account.next_grant_id, 0);
    assert_eq!(account.bump, bump);
    assert_eq!(account.vault_bump, vault_bump);
}

#[test]
fn creates_account_paid_by_separate_payer() {
    let mut svm = setup();
    let owner = Keypair::new();
    let payer = funded_keypair(&mut svm);
    let ix = create_account_ix(
        &owner.pubkey(),
        &payer.pubkey(),
        ed25519_devices(&[owner.pubkey()]),
        1,
    );

    send(&mut svm, &[ix], &payer, &[&owner]).expect("create_account failed");

    let account: CustodyAccount = fetch(&svm, &account_pda(&owner.pubkey()).0);
    assert_eq!(account.owner, owner.pubkey());
    assert_eq!(account.devices, ed25519_devices(&[owner.pubkey()]));
    assert_eq!(balance(&svm, &owner.pubkey()), 0);
}

#[test]
fn accepts_max_devices() {
    let mut svm = setup();
    let owner = funded_keypair(&mut svm);
    let mut devices = ed25519_devices(&[owner.pubkey()]);
    devices.extend((1..MAX_DEVICES).map(|_| Device::Ed25519(Pubkey::new_unique())));

    let address = create_account(&mut svm, &owner, devices.clone(), 1);

    let account: CustodyAccount = fetch(&svm, &address);
    assert_eq!(account.devices, devices);
}

#[test]
fn rejects_empty_devices() {
    let mut svm = setup();
    let owner = funded_keypair(&mut svm);
    let ix = create_account_ix(&owner.pubkey(), &owner.pubkey(), vec![], 1);

    assert_custody_error(send(&mut svm, &[ix], &owner, &[]), CustodyError::NoDevices);
}

#[test]
fn rejects_too_many_devices() {
    let mut svm = setup();
    let owner = funded_keypair(&mut svm);
    let mut devices = ed25519_devices(&[owner.pubkey()]);
    devices.extend((0..MAX_DEVICES).map(|_| Device::Ed25519(Pubkey::new_unique())));
    let ix = create_account_ix(&owner.pubkey(), &owner.pubkey(), devices, 1);

    assert_custody_error(
        send(&mut svm, &[ix], &owner, &[]),
        CustodyError::TooManyDevices,
    );
}

#[test]
fn rejects_duplicate_devices() {
    let mut svm = setup();
    let owner = funded_keypair(&mut svm);
    let device = Pubkey::new_unique();
    let devices = ed25519_devices(&[owner.pubkey(), device, device]);
    let ix = create_account_ix(&owner.pubkey(), &owner.pubkey(), devices, 1);

    assert_custody_error(
        send(&mut svm, &[ix], &owner, &[]),
        CustodyError::DuplicateDevice,
    );
}

#[test]
fn rejects_owner_not_among_devices() {
    let mut svm = setup();
    let owner = funded_keypair(&mut svm);
    let ix = create_account_ix(
        &owner.pubkey(),
        &owner.pubkey(),
        ed25519_devices(&[Pubkey::new_unique()]),
        1,
    );

    assert_custody_error(
        send(&mut svm, &[ix], &owner, &[]),
        CustodyError::OwnerNotDevice,
    );
}

#[test]
fn rejects_second_account_for_same_owner() {
    let mut svm = setup();
    let owner = funded_keypair(&mut svm);
    create_account(&mut svm, &owner, ed25519_devices(&[owner.pubkey()]), 1);
    let ix = create_account_ix(
        &owner.pubkey(),
        &owner.pubkey(),
        ed25519_devices(&[owner.pubkey()]),
        1,
    );

    let failed = send(&mut svm, &[ix], &owner, &[]).expect_err("second account was created");

    assert_eq!(
        failed.err,
        TransactionError::InstructionError(0, InstructionError::Custom(0))
    );
    assert!(failed
        .meta
        .logs
        .iter()
        .any(|log| log.contains("already in use")));
}

#[test]
fn vault_receives_plain_sol_deposit() {
    let mut svm = setup();
    let owner = funded_keypair(&mut svm);
    let address = create_account(&mut svm, &owner, ed25519_devices(&[owner.pubkey()]), 1);
    let (vault, _) = vault_pda(&address);
    let depositor = funded_keypair(&mut svm);

    transfer_sol(&mut svm, &depositor, &vault, 1_000_000_000);

    assert_eq!(balance(&svm, &vault), 1_000_000_000);
}

#[test]
fn vault_receives_plain_token_deposit() {
    let mut svm = setup();
    let owner = funded_keypair(&mut svm);
    let address = create_account(&mut svm, &owner, ed25519_devices(&[owner.pubkey()]), 1);
    let (vault, _) = vault_pda(&address);
    let depositor = funded_keypair(&mut svm);
    let mint = create_mint(
        &mut svm,
        &depositor,
        &depositor.pubkey(),
        6,
        &TOKEN_PROGRAM_ID,
    );
    let vault_ata = create_ata(&mut svm, &depositor, &mint, &vault);

    mint_to(&mut svm, &depositor, &mint, &depositor, &vault_ata, 500);

    assert_eq!(token_balance(&svm, &vault_ata), 500);
}
