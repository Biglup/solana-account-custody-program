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

//! Tests for staking the SOL of an account vault.
//!
//! The stake program LiteSVM loads activates and deactivates stake under
//! its own rules. The tests delegate to a vote account stored directly in
//! LiteSVM and move the clock one epoch at a time. The stake history of the
//! harness is empty, so activation and cooldown complete within one epoch.

#![allow(clippy::result_large_err)]

mod common;

use account_custody::CustodyError;
use anchor_lang::{
    error::ErrorCode,
    prelude::Pubkey,
    solana_program::instruction::{error::InstructionError, Instruction},
};
use anchor_spl::stake::StakeAccount;
use common::*;
use litesvm::{types::TransactionResult, LiteSVM};
use solana_signer::Signer;
use solana_stake_interface::state::StakeStateV2;
use solana_system_interface::error::SystemError;
use solana_transaction_error::TransactionError;
use std::slice;

/// Lamports deposited to the vault.
const DEPOSIT: u64 = 5_000_000_000;

/// Lamports delegated by each stake.
const STAKE: u64 = 2_000_000_000;

/// Index of the stake account under test.
const INDEX: u32 = 0;

/// An account with [`DEPOSIT`] lamports in its vault and a vote account to
/// delegate to.
struct Staker {
    /// The account and its devices.
    fixture: Fixture,
    /// Vote account the stake is delegated to.
    vote: Pubkey,
}

/// Creates an account of two devices with [`DEPOSIT`] lamports in its
/// vault, and a vote account.
fn staker(svm: &mut LiteSVM) -> Staker {
    let fixture = account_with_two_devices(svm);
    let depositor = funded_keypair(svm);
    transfer_sol(svm, &depositor, &fixture.vault, DEPOSIT);
    Staker {
        fixture,
        vote: create_vote_account(svm),
    }
}

/// Returns the rent exempt reserve of a stake account.
fn stake_rent(svm: &LiteSVM) -> u64 {
    svm.minimum_balance_for_rent_exemption(StakeStateV2::size_of())
}

/// Sends `ix` signed by the owner of `staker`.
fn send_by_owner(svm: &mut LiteSVM, staker: &Staker, ix: Instruction) -> TransactionResult {
    send(svm, &[ix], &staker.fixture.owner, &[])
}

/// Stakes [`STAKE`] lamports in stake account `index` of `staker`, signed
/// by its owner.
fn stake(svm: &mut LiteSVM, staker: &Staker, index: u32) {
    let ix = stake_sol_ix(
        &staker.fixture.owner.pubkey(),
        &staker.fixture.address,
        index,
        &staker.vote,
        STAKE,
    );
    send_by_owner(svm, staker, ix).expect("stake_sol failed");
}

/// Deactivates stake account `index` of `staker`, signed by its owner.
fn deactivate(svm: &mut LiteSVM, staker: &Staker, index: u32) {
    let ix = deactivate_stake_ix(
        &staker.fixture.owner.pubkey(),
        &staker.fixture.address,
        index,
    );
    send_by_owner(svm, staker, ix).expect("deactivate_stake failed");
}

/// Builds a `withdraw_stake` of `amount` lamports from stake account
/// `index` of `staker`, signed by its owner.
fn withdraw_ix(staker: &Staker, index: u32, amount: u64) -> Instruction {
    withdraw_stake_ix(
        &staker.fixture.owner.pubkey(),
        &staker.fixture.address,
        index,
        amount,
    )
}

/// Returns `ix` with every reference to `from` pointing to `to` instead.
fn substitute(mut ix: Instruction, from: &Pubkey, to: &Pubkey) -> Instruction {
    for meta in ix.accounts.iter_mut().filter(|meta| meta.pubkey == *from) {
        meta.pubkey = *to;
    }
    ix
}

/// Asserts that `result` failed in the stake program with `expected`.
fn assert_stake_error(result: TransactionResult, expected: InstructionError) {
    assert_transaction_error(result, TransactionError::InstructionError(0, expected));
}

#[test]
fn stakes_deactivates_and_withdraws_back_to_vault() {
    let mut svm = setup();
    let staker = staker(&mut svm);
    let address = staker.fixture.address;
    let vault = staker.fixture.vault;
    let stake_account = stake_pda(&address, INDEX);
    let rent = stake_rent(&svm);

    stake(&mut svm, &staker, INDEX);

    assert_eq!(balance(&svm, &vault), DEPOSIT - STAKE - rent);
    assert_eq!(balance(&svm, &stake_account), STAKE + rent);
    let StakeStateV2::Stake(meta, delegated, _) = *fetch::<StakeAccount>(&svm, &stake_account)
    else {
        panic!("stake account is not delegated");
    };
    assert_eq!(meta.authorized.staker, vault);
    assert_eq!(meta.authorized.withdrawer, vault);
    assert_eq!(delegated.delegation.voter_pubkey, staker.vote);
    assert_eq!(delegated.delegation.stake, STAKE);

    next_epoch(&mut svm);
    deactivate(&mut svm, &staker, INDEX);
    next_epoch(&mut svm);
    send_by_owner(&mut svm, &staker, withdraw_ix(&staker, INDEX, STAKE + rent))
        .expect("withdraw_stake failed");

    assert_eq!(balance(&svm, &vault), DEPOSIT);
    assert!(svm.get_account(&stake_account).is_none());
}

#[test]
fn partial_withdrawal_keeps_stake_account() {
    let mut svm = setup();
    let staker = staker(&mut svm);
    let stake_account = stake_pda(&staker.fixture.address, INDEX);
    let rent = stake_rent(&svm);
    stake(&mut svm, &staker, INDEX);
    deactivate(&mut svm, &staker, INDEX);
    next_epoch(&mut svm);

    send_by_owner(&mut svm, &staker, withdraw_ix(&staker, INDEX, STAKE))
        .expect("withdraw_stake failed");

    assert_eq!(balance(&svm, &stake_account), rent);
    assert_eq!(balance(&svm, &staker.fixture.vault), DEPOSIT - rent);
}

#[test]
fn reuses_index_after_full_withdrawal() {
    let mut svm = setup();
    let staker = staker(&mut svm);
    let rent = stake_rent(&svm);
    stake(&mut svm, &staker, INDEX);
    deactivate(&mut svm, &staker, INDEX);
    next_epoch(&mut svm);
    send_by_owner(&mut svm, &staker, withdraw_ix(&staker, INDEX, STAKE + rent))
        .expect("withdraw_stake failed");

    stake(&mut svm, &staker, INDEX);

    assert_eq!(
        balance(&svm, &stake_pda(&staker.fixture.address, INDEX)),
        STAKE + rent
    );
}

#[test]
fn rejects_index_in_use() {
    let mut svm = setup();
    let staker = staker(&mut svm);
    stake(&mut svm, &staker, INDEX);
    let ix = stake_sol_ix(
        &staker.fixture.owner.pubkey(),
        &staker.fixture.address,
        INDEX,
        &staker.vote,
        STAKE,
    );

    let result = send_by_owner(&mut svm, &staker, ix);

    assert_transaction_error(
        result,
        TransactionError::InstructionError(
            0,
            InstructionError::Custom(SystemError::AccountAlreadyInUse as u32),
        ),
    );
}

#[test]
fn stakes_at_prefunded_index() {
    let mut svm = setup();
    let staker = staker(&mut svm);
    let address = staker.fixture.address;
    let rent = stake_rent(&svm);
    let stranger = funded_keypair(&mut svm);
    let short = stake_pda(&address, INDEX);
    let surplus = stake_pda(&address, INDEX + 1);
    transfer_sol(&mut svm, &stranger, &short, STAKE / 2);
    transfer_sol(&mut svm, &stranger, &surplus, STAKE + rent + 1);

    stake(&mut svm, &staker, INDEX);
    stake(&mut svm, &staker, INDEX + 1);

    assert_eq!(
        balance(&svm, &staker.fixture.vault),
        DEPOSIT - STAKE / 2 - rent
    );
    assert_eq!(balance(&svm, &short), STAKE + rent);
    assert_eq!(balance(&svm, &surplus), STAKE + rent + 1);
    let StakeStateV2::Stake(_, delegated, _) = *fetch::<StakeAccount>(&svm, &surplus) else {
        panic!("stake account is not delegated");
    };
    assert_eq!(delegated.delegation.stake, STAKE + 1);
}

#[test]
fn rejects_stake_leaving_vault_below_rent_exemption() {
    let mut svm = setup();
    let staker = staker(&mut svm);
    let ix = stake_sol_ix(
        &staker.fixture.owner.pubkey(),
        &staker.fixture.address,
        INDEX,
        &staker.vote,
        DEPOSIT - stake_rent(&svm) - 1,
    );
    let account_index = account_index(
        slice::from_ref(&ix),
        &staker.fixture.owner.pubkey(),
        &staker.fixture.vault,
    );

    assert_transaction_error(
        send_by_owner(&mut svm, &staker, ix),
        TransactionError::InsufficientFundsForRent { account_index },
    );
    assert_eq!(balance(&svm, &staker.fixture.vault), DEPOSIT);
}

#[test]
fn stake_instructions_need_threshold() {
    let mut svm = setup();
    let owner = funded_keypair(&mut svm);
    let second = funded_keypair(&mut svm);
    let address = create_account(
        &mut svm,
        &owner,
        ed25519_devices(&[owner.pubkey(), second.pubkey()]),
        2,
    );
    transfer_sol(&mut svm, &owner, &vault_pda(&address).0, DEPOSIT);
    let vote = create_vote_account(&mut svm);
    let device = owner.pubkey();
    let steps = [
        stake_sol_ix(&device, &address, INDEX, &vote, STAKE),
        deactivate_stake_ix(&device, &address, INDEX),
        withdraw_stake_ix(&device, &address, INDEX, STAKE),
    ];

    for ix in steps {
        assert_custody_error(
            send(&mut svm, slice::from_ref(&ix), &owner, &[]),
            CustodyError::NotEnoughApprovals,
        );
        send(
            &mut svm,
            &[with_approvals(ix, &[&second.pubkey()])],
            &owner,
            &[&second],
        )
        .expect("approved instruction failed");
        next_epoch(&mut svm);
    }

    assert_eq!(balance(&svm, &stake_pda(&address, INDEX)), stake_rent(&svm));
}

#[test]
fn rejects_stranger_staking() {
    let mut svm = setup();
    let staker = staker(&mut svm);
    let stranger = funded_keypair(&mut svm);
    let ix = stake_sol_ix(
        &stranger.pubkey(),
        &staker.fixture.address,
        INDEX,
        &staker.vote,
        STAKE,
    );

    assert_custody_error(
        send(&mut svm, &[ix], &stranger, &[]),
        CustodyError::NotDevice,
    );
    assert_eq!(balance(&svm, &staker.fixture.vault), DEPOSIT);
}

#[test]
fn rejects_stake_account_of_another_index() {
    let mut svm = setup();
    let staker = staker(&mut svm);
    let address = staker.fixture.address;
    stake(&mut svm, &staker, INDEX);
    deactivate(&mut svm, &staker, INDEX);
    next_epoch(&mut svm);
    let staked = stake_pda(&address, INDEX);
    let other = stake_pda(&address, INDEX + 1);
    let device = staker.fixture.owner.pubkey();
    let attempts = [
        deactivate_stake_ix(&device, &address, INDEX + 1),
        withdraw_stake_ix(&device, &address, INDEX + 1, STAKE),
    ];

    for ix in attempts {
        let ix = substitute(ix, &other, &staked);
        assert_anchor_error(
            send_by_owner(&mut svm, &staker, ix),
            ErrorCode::ConstraintSeeds,
        );
    }
    assert_eq!(
        balance(&svm, &staker.fixture.vault),
        DEPOSIT - STAKE - stake_rent(&svm)
    );
}

#[test]
fn rejects_stake_account_of_another_account() {
    let mut svm = setup();
    let victim = staker(&mut svm);
    let attacker = staker(&mut svm);
    stake(&mut svm, &victim, INDEX);
    deactivate(&mut svm, &victim, INDEX);
    next_epoch(&mut svm);
    let victim_stake = stake_pda(&victim.fixture.address, INDEX);
    let own_stake = stake_pda(&attacker.fixture.address, INDEX);
    let device = attacker.fixture.owner.pubkey();
    let address = attacker.fixture.address;
    let attempts = [
        deactivate_stake_ix(&device, &address, INDEX),
        withdraw_stake_ix(&device, &address, INDEX, STAKE),
    ];

    for ix in attempts {
        let ix = substitute(ix, &own_stake, &victim_stake);
        assert_anchor_error(
            send_by_owner(&mut svm, &attacker, ix),
            ErrorCode::ConstraintSeeds,
        );
    }
    assert_eq!(balance(&svm, &victim_stake), STAKE + stake_rent(&svm));
    assert_eq!(balance(&svm, &attacker.fixture.vault), DEPOSIT);
}

#[test]
fn rejects_withdrawal_before_deactivation() {
    let mut svm = setup();
    let staker = staker(&mut svm);
    let stake_account = stake_pda(&staker.fixture.address, INDEX);
    stake(&mut svm, &staker, INDEX);
    next_epoch(&mut svm);

    assert_stake_error(
        send_by_owner(&mut svm, &staker, withdraw_ix(&staker, INDEX, STAKE)),
        InstructionError::InsufficientFunds,
    );

    deactivate(&mut svm, &staker, INDEX);

    assert_stake_error(
        send_by_owner(&mut svm, &staker, withdraw_ix(&staker, INDEX, STAKE)),
        InstructionError::InsufficientFunds,
    );
    assert_eq!(balance(&svm, &stake_account), STAKE + stake_rent(&svm));
}
