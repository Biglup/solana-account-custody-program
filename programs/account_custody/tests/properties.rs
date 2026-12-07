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

//! Property tests of the grant spend rules.
//!
//! For random caps and sequences of spend amounts, the total spent never
//! exceeds the cap, no single spend exceeds the per call cap, and the
//! remaining cap always equals the cap minus the sum of accepted spends.
//! For random sequences of spends and waits under a grant that refills
//! every period, the total spent within each period never exceeds the cap.
//! For random sequences of honest and hostile calls, the grant vault never
//! loses more of the grant's mint than the cap.

mod common;

use std::collections::BTreeMap;

use account_custody::{CustodyAccount, Grant, IssueGrantParams, MIN_PERIOD};
use anchor_lang::prelude::Pubkey;
use anchor_spl::associated_token::get_associated_token_address;
use common::*;
use proptest::prelude::*;
use solana_signer::Signer;
use test_dex::{ID as TEST_DEX_ID, OVERCHARGE, RATE};

/// Expiry of the grants spent directly through [`Grant::spend`].
const EXPIRES_AT: i64 = 1_000;

/// Lamports deposited to the vault in the transaction sequence property.
const DEPOSIT: u64 = 1_000_000_000;

/// Seconds between issuance and the expiry of the transaction sequence grant.
const LIFETIME: i64 = 3_600;

/// Tokens of the grant's mint moved to the grant vault in the call sequence
/// property, more than any issuable cap.
const FUNDS: u64 = 10_000;

/// Returns a live SOL grant of `account` with the given caps.
fn grant(account: &CustodyAccount, per_call_cap: u64, cap: u64) -> Grant {
    Grant {
        account: Pubkey::new_unique(),
        id: 0,
        grantee: Pubkey::new_unique(),
        generation: account.generation,
        mint: None,
        per_call_cap,
        cap,
        remaining: cap,
        period: 0,
        last_reset: 0,
        expires_at: EXPIRES_AT,
        recipients: vec![],
        programs: vec![],
        bump: 0,
    }
}

/// Returns an account at generation 0 with one device.
fn account() -> CustodyAccount {
    CustodyAccount {
        owner: Pubkey::new_unique(),
        devices: ed25519_devices(&[Pubkey::new_unique()]),
        threshold: 1,
        generation: 0,
        next_grant_id: 0,
        nonce: 0,
        bump: 0,
        vault_bump: 0,
    }
}

/// Spends each of `amounts` from a new grant with the given caps.
///
/// Returns the accepted amounts and the grant after the last spend.
fn spend_all(per_call_cap: u64, cap: u64, amounts: &[u64]) -> (Vec<u64>, Grant) {
    let account = account();
    let mut grant = grant(&account, per_call_cap, cap);
    let recipient = Pubkey::new_unique();
    let accepted = amounts
        .iter()
        .copied()
        .filter(|amount| {
            grant
                .spend(&account, EXPIRES_AT, *amount, &recipient)
                .is_ok()
        })
        .collect();
    (accepted, grant)
}

/// Spends under a grant with the given caps that refills every `period`
/// from timestamp `start`, waiting each step's seconds before spending its
/// amount.
///
/// Returns the accepted total of each period by period index, the grant
/// after the last spend and the timestamp of the last spend.
fn spend_over_time(
    per_call_cap: u64,
    cap: u64,
    period: i64,
    start: i64,
    steps: &[(i64, u64)],
) -> (BTreeMap<i64, u128>, Grant, i64) {
    let account = account();
    let mut grant = Grant {
        period,
        last_reset: start,
        expires_at: i64::MAX,
        ..grant(&account, per_call_cap, cap)
    };
    let recipient = Pubkey::new_unique();
    let mut spent = BTreeMap::new();
    let mut now = start;
    for (wait, amount) in steps {
        now += wait;
        if grant.spend(&account, now, *amount, &recipient).is_ok() {
            *spent.entry((now - start) / period).or_default() += u128::from(*amount);
        }
    }
    (spent, grant, now)
}

/// Returns the sum of `amounts` without overflow.
fn total(amounts: &[u64]) -> u128 {
    amounts.iter().map(|amount| u128::from(*amount)).sum()
}

/// Caps that are either small, so most spends land, or anywhere in range.
fn cap() -> impl Strategy<Value = u64> {
    prop_oneof![1..=1_000u64, 1..=u64::MAX]
}

/// Spend amounts that are either small, zero included, or anywhere in range.
fn amounts() -> impl Strategy<Value = Vec<u64>> {
    prop::collection::vec(prop_oneof![0..=1_200u64, any::<u64>()], 1..32)
}

/// A period of at least [`MIN_PERIOD`], and steps of a wait, from none to
/// a few periods, and a spend amount.
fn period_and_steps() -> impl Strategy<Value = (i64, Vec<(i64, u64)>)> {
    (MIN_PERIOD..=10 * MIN_PERIOD).prop_flat_map(|period| {
        let wait = prop_oneof![0..=period / 4, 0..=3 * period];
        let amount = prop_oneof![0..=1_200u64, any::<u64>()];
        (Just(period), prop::collection::vec((wait, amount), 1..64))
    })
}

/// A non zero unix timestamp at which a refilling grant starts.
fn start() -> impl Strategy<Value = i64> {
    1..=i64::from(u32::MAX)
}

/// A per call cap and a cap that `issue_grant` accepts.
fn issuable_caps() -> impl Strategy<Value = (u64, u64)> {
    (1..=1_000u64).prop_flat_map(|per_call_cap| (Just(per_call_cap), per_call_cap..=3_000))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// The sum of accepted spends never exceeds the cap.
    #[test]
    fn total_spent_never_exceeds_cap(
        per_call_cap in cap(),
        cap in cap(),
        amounts in amounts(),
    ) {
        let (accepted, _) = spend_all(per_call_cap, cap, &amounts);

        prop_assert!(total(&accepted) <= u128::from(cap));
    }

    /// Every accepted spend is greater than zero and within the per call cap.
    #[test]
    fn no_spend_exceeds_per_call_cap(
        per_call_cap in cap(),
        cap in cap(),
        amounts in amounts(),
    ) {
        let (accepted, _) = spend_all(per_call_cap, cap, &amounts);

        prop_assert!(accepted.iter().all(|amount| *amount > 0 && *amount <= per_call_cap));
    }

    /// The remaining cap equals the cap minus the sum of accepted spends.
    #[test]
    fn remaining_is_cap_minus_accepted(
        per_call_cap in cap(),
        cap in cap(),
        amounts in amounts(),
    ) {
        let (accepted, grant) = spend_all(per_call_cap, cap, &amounts);

        prop_assert_eq!(u128::from(grant.remaining), u128::from(cap) - total(&accepted));
    }

    /// Under a refilling grant, the sum of accepted spends within each
    /// period never exceeds the cap.
    #[test]
    fn spent_per_period_never_exceeds_cap(
        per_call_cap in cap(),
        cap in cap(),
        (period, steps) in period_and_steps(),
        start in start(),
    ) {
        let (spent, _, _) = spend_over_time(per_call_cap, cap, period, start, &steps);

        prop_assert!(spent.values().all(|total| *total <= u128::from(cap)));
    }

    /// Under a refilling grant, the current period starts a whole number
    /// of periods after the start, and the remaining cap is the cap minus
    /// what was accepted within it.
    #[test]
    fn remaining_is_cap_minus_spent_in_current_period(
        per_call_cap in cap(),
        cap in cap(),
        (period, steps) in period_and_steps(),
        start in start(),
    ) {
        let (spent, grant, now) = spend_over_time(per_call_cap, cap, period, start, &steps);
        let index = (now - start) / period;
        let spent_now = spent.get(&index).copied().unwrap_or_default();

        prop_assert_eq!(grant.last_reset, start + index * period);
        prop_assert_eq!(u128::from(grant.remaining), u128::from(cap) - spent_now);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Real `spend_sol` transactions accept exactly the spends the rules
    /// allow, and the vault and remaining cap move by the accepted total.
    #[test]
    fn spend_sol_sequence_follows_rules(
        (per_call_cap, cap) in issuable_caps(),
        amounts in prop::collection::vec(0..=1_200u64, 1..8),
    ) {
        let mut svm = setup();
        let fixture = account_with_two_devices(&mut svm);
        let depositor = funded_keypair(&mut svm);
        transfer_sol(&mut svm, &depositor, &fixture.vault, DEPOSIT);
        let grantee = funded_keypair(&mut svm);
        let params = IssueGrantParams {
            grantee: grantee.pubkey(),
            mint: None,
            per_call_cap,
            cap,
            period: 0,
            expires_at: now(&svm) + LIFETIME,
            recipients: vec![],
            programs: vec![],
        };
        let grant = issue_grant(&mut svm, &fixture.owner, &fixture.address, 0, params);
        let mut remaining = cap;
        let mut spent = 0;

        for amount in amounts {
            let allowed = amount > 0 && amount <= per_call_cap && amount <= remaining;
            let ix = spend_sol_ix(
                &grantee.pubkey(),
                &fixture.address,
                &grant,
                &grantee.pubkey(),
                amount,
            );

            let accepted = send(&mut svm, &[ix], &grantee, &[]).is_ok();

            prop_assert_eq!(accepted, allowed);
            if accepted {
                remaining -= amount;
                spent += amount;
            }
        }

        prop_assert!(spent <= cap);
        prop_assert_eq!(fetch::<Grant>(&svm, &grant).remaining, cap - spent);
        prop_assert_eq!(balance(&svm, &fixture.vault), DEPOSIT - spent);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    /// Real `call_with_grant` transactions, each an honest swap or a
    /// `take_more` that pays nothing back, accept exactly the calls whose
    /// outflow fits both caps, and the grant vault never loses more of the
    /// grant's mint than the cap.
    #[test]
    fn call_sequence_never_loses_more_than_cap(
        (per_call_cap, cap) in issuable_caps(),
        calls in prop::collection::vec((0..=1_200u64, any::<bool>()), 1..8),
    ) {
        let mut svm = setup_with_test_dex();
        let pool = create_pool(&mut svm, &TOKEN_PROGRAM_ID);
        let fixture = account_with_two_devices(&mut svm);
        let owner = &fixture.owner;
        let vault_a = create_ata(&mut svm, owner, &pool.mint_a, &fixture.vault);
        mint_to(&mut svm, owner, &pool.mint_a, &pool.issuer, &vault_a, FUNDS);
        let grantee = funded_keypair(&mut svm);
        let params = IssueGrantParams {
            grantee: grantee.pubkey(),
            mint: Some(pool.mint_a),
            per_call_cap,
            cap,
            period: 0,
            expires_at: now(&svm) + LIFETIME,
            recipients: vec![],
            programs: vec![TEST_DEX_ID],
        };
        let grant = issue_grant(&mut svm, owner, &fixture.address, 0, params);
        let fund = fund_grant_ix(
            &owner.pubkey(),
            &owner.pubkey(),
            &fixture.address,
            0,
            &pool.mint_a,
            &TOKEN_PROGRAM_ID,
            FUNDS,
        );
        send(&mut svm, &[fund], owner, &[]).expect("fund_grant failed");
        let grant_vault = grant_vault_pda(&fixture.address, 0);
        let grant_vault_a = get_associated_token_address(&grant_vault, &pool.mint_a);
        let grant_vault_b = create_ata(&mut svm, owner, &pool.mint_b, &grant_vault);
        let mut remaining = cap;

        for (amount, hostile) in calls {
            let (inner, outflow) = if hostile {
                let take = take_more_ix(&grant_vault, &pool.mint_a, &grant_vault_a, &pool.pool_a, amount);
                (take, amount * OVERCHARGE)
            } else {
                let swap = swap_ix(&pool, &grant_vault, &grant_vault_a, &grant_vault_b, amount, amount * RATE);
                (swap, amount)
            };
            let allowed = outflow <= per_call_cap && outflow <= remaining;
            let ix = call_with_grant_ix(&grantee.pubkey(), &fixture.address, 0, inner);

            let accepted = send(&mut svm, &[ix], &grantee, &[]).is_ok();

            prop_assert_eq!(accepted, allowed);
            if accepted {
                remaining -= outflow;
            }
            let lost = FUNDS - token_balance(&svm, &grant_vault_a);
            prop_assert!(lost <= cap);
            prop_assert_eq!(lost, cap - remaining);
            prop_assert_eq!(fetch::<Grant>(&svm, &grant).remaining, remaining);
        }
    }
}
