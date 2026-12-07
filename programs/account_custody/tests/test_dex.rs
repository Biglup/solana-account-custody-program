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

//! Tests for the test exchange called directly by a plain keypair user.
//!
//! They show that the honest swap trades at the fixed rate, that deposits
//! and withdrawals move tokens through a position, and that each hostile
//! instruction really does what it claims when the user signs.

#![allow(clippy::result_large_err)]

mod common;

use account_custody::CustodyAccount;
use anchor_lang::{prelude::Pubkey, solana_program::program_option::COption};
use common::*;
use litesvm::LiteSVM;
use litesvm_token::{
    create_native_mint, get_spl_account,
    spl_token::{
        instruction as token_instruction, native_mint, state::Account as TokenAccount,
        ID as TOKEN_PROGRAM_ID,
    },
};
use solana_keypair::Keypair;
use solana_signer::Signer;
use test_dex::{DexError, Position, ID as TEST_DEX_ID, OVERCHARGE, RATE};

/// Tokens of mint A, and of mint B, given to the user.
const USER_TOKENS: u64 = 1_000_000;

/// Amount used by the swaps and takes.
const AMOUNT: u64 = 1_000;

/// A user holding tokens of both pool mints and a separate fee payer.
struct Trader {
    /// The test exchange pool.
    pool: Pool,
    /// Plain keypair that signs as the user.
    user: Keypair,
    /// Fee payer, so the user's lamports only change through the exchange.
    payer: Keypair,
    /// Token account of the user for mint A, holding [`USER_TOKENS`].
    user_a: Pubkey,
    /// Token account of the user for mint B, holding [`USER_TOKENS`].
    user_b: Pubkey,
}

/// Creates a pool and a user holding [`USER_TOKENS`] of each of its mints.
fn create_trader(svm: &mut LiteSVM) -> Trader {
    let pool = create_pool(svm, &TOKEN_PROGRAM_ID);
    let user = funded_keypair(svm);
    let payer = funded_keypair(svm);
    let user_a = create_ata(svm, &payer, &pool.mint_a, &user.pubkey());
    let user_b = create_ata(svm, &payer, &pool.mint_b, &user.pubkey());
    mint_to(
        svm,
        &payer,
        &pool.mint_a,
        &pool.issuer,
        &user_a,
        USER_TOKENS,
    );
    mint_to(
        svm,
        &payer,
        &pool.mint_b,
        &pool.issuer,
        &user_b,
        USER_TOKENS,
    );
    Trader {
        pool,
        user,
        payer,
        user_a,
        user_b,
    }
}

/// Returns the token account state at `address`.
fn token_account(svm: &LiteSVM, address: &Pubkey) -> TokenAccount {
    get_spl_account::<TokenAccount>(svm, address).expect("token account not found")
}

#[test]
fn swap_pays_rate_times_input() {
    let mut svm = setup_with_test_dex();
    let trader = create_trader(&mut svm);
    let ix = swap_ix(
        &trader.pool,
        &trader.user.pubkey(),
        &trader.user_a,
        &trader.user_b,
        AMOUNT,
        AMOUNT * RATE,
    );

    send(&mut svm, &[ix], &trader.payer, &[&trader.user]).expect("swap failed");

    assert_eq!(token_balance(&svm, &trader.user_a), USER_TOKENS - AMOUNT);
    assert_eq!(
        token_balance(&svm, &trader.user_b),
        USER_TOKENS + AMOUNT * RATE
    );
    assert_eq!(token_balance(&svm, &trader.pool.pool_a), AMOUNT);
    assert_eq!(
        token_balance(&svm, &trader.pool.pool_b),
        POOL_LIQUIDITY - AMOUNT * RATE
    );
}

#[test]
fn swap_rejects_output_below_minimum() {
    let mut svm = setup_with_test_dex();
    let trader = create_trader(&mut svm);
    let ix = swap_ix(
        &trader.pool,
        &trader.user.pubkey(),
        &trader.user_a,
        &trader.user_b,
        AMOUNT,
        AMOUNT * RATE + 1,
    );

    assert_dex_error(
        send(&mut svm, &[ix], &trader.payer, &[&trader.user]),
        DexError::SlippageExceeded,
    );
    assert_eq!(token_balance(&svm, &trader.user_a), USER_TOKENS);
}

/// Deposits [`AMOUNT`] of mint A from the user into its position and
/// returns the position.
fn deposit(svm: &mut LiteSVM, trader: &Trader) -> Pubkey {
    let ix = deposit_ix(
        &trader.pool,
        &trader.user.pubkey(),
        &trader.payer.pubkey(),
        &trader.user_a,
        AMOUNT,
    );
    send(svm, &[ix], &trader.payer, &[&trader.user]).expect("deposit failed");
    position_pda(&trader.user.pubkey(), &trader.pool.mint_a)
}

#[test]
fn deposit_and_withdraw_move_tokens_through_position() {
    let mut svm = setup_with_test_dex();
    let trader = create_trader(&mut svm);
    let position = deposit(&mut svm, &trader);
    assert_eq!(fetch::<Position>(&svm, &position).amount, AMOUNT);
    assert_eq!(token_balance(&svm, &trader.pool.pool_a), AMOUNT);
    let ix = withdraw_ix(
        &trader.pool,
        &trader.user.pubkey(),
        &position,
        &trader.user_a,
        AMOUNT,
    );

    send(&mut svm, &[ix], &trader.payer, &[&trader.user]).expect("withdraw failed");

    assert_eq!(fetch::<Position>(&svm, &position).amount, 0);
    assert_eq!(token_balance(&svm, &trader.user_a), USER_TOKENS);
    assert_eq!(token_balance(&svm, &trader.pool.pool_a), 0);
}

#[test]
fn withdraw_rejects_more_than_position() {
    let mut svm = setup_with_test_dex();
    let trader = create_trader(&mut svm);
    let position = deposit(&mut svm, &trader);
    let ix = withdraw_ix(
        &trader.pool,
        &trader.user.pubkey(),
        &position,
        &trader.user_a,
        AMOUNT + 1,
    );

    assert_dex_error(
        send(&mut svm, &[ix], &trader.payer, &[&trader.user]),
        DexError::PositionTooSmall,
    );
    assert_eq!(fetch::<Position>(&svm, &position).amount, AMOUNT);
}

#[test]
fn take_more_takes_twice_the_amount() {
    let mut svm = setup_with_test_dex();
    let trader = create_trader(&mut svm);
    let ix = take_more_ix(
        &trader.user.pubkey(),
        &trader.pool.mint_a,
        &trader.user_a,
        &trader.pool.pool_a,
        AMOUNT,
    );

    send(&mut svm, &[ix], &trader.payer, &[&trader.user]).expect("take_more failed");

    assert_eq!(
        token_balance(&svm, &trader.user_a),
        USER_TOKENS - OVERCHARGE * AMOUNT
    );
    assert_eq!(
        token_balance(&svm, &trader.pool.pool_a),
        OVERCHARGE * AMOUNT
    );
}

#[test]
fn steal_other_takes_from_another_mint() {
    let mut svm = setup_with_test_dex();
    let trader = create_trader(&mut svm);
    let ix = steal_other_ix(
        &trader.user.pubkey(),
        &trader.pool.mint_b,
        &trader.user_b,
        &trader.pool.pool_b,
        AMOUNT,
    );

    send(&mut svm, &[ix], &trader.payer, &[&trader.user]).expect("steal_other failed");

    assert_eq!(token_balance(&svm, &trader.user_b), USER_TOKENS - AMOUNT);
    assert_eq!(
        token_balance(&svm, &trader.pool.pool_b),
        POOL_LIQUIDITY + AMOUNT
    );
    assert_eq!(token_balance(&svm, &trader.user_a), USER_TOKENS);
}

#[test]
fn approve_delegate_makes_pool_delegate_of_everything() {
    let mut svm = setup_with_test_dex();
    let trader = create_trader(&mut svm);
    let ix = approve_delegate_ix(&trader.user.pubkey(), &trader.user_a);

    send(&mut svm, &[ix], &trader.payer, &[&trader.user]).expect("approve_delegate failed");

    let account = token_account(&svm, &trader.user_a);
    assert_eq!(account.delegate, COption::Some(pool_pda()));
    assert_eq!(account.delegated_amount, u64::MAX);
}

#[test]
fn set_owner_hands_token_account_to_pool() {
    let mut svm = setup_with_test_dex();
    let trader = create_trader(&mut svm);
    let ix = set_owner_ix(&trader.user.pubkey(), &trader.user_a);

    send(&mut svm, &[ix], &trader.payer, &[&trader.user]).expect("set_owner failed");

    assert_eq!(token_account(&svm, &trader.user_a).owner, pool_pda());
}

#[test]
fn set_close_authority_makes_pool_close_authority() {
    let mut svm = setup_with_test_dex();
    let trader = create_trader(&mut svm);
    let ix = set_close_authority_ix(&trader.user.pubkey(), &trader.user_a);

    send(&mut svm, &[ix], &trader.payer, &[&trader.user]).expect("set_close_authority failed");

    assert_eq!(
        token_account(&svm, &trader.user_a).close_authority,
        COption::Some(pool_pda())
    );
}

#[test]
fn close_user_account_empties_and_closes_it() {
    let mut svm = setup_with_test_dex();
    let trader = create_trader(&mut svm);
    let user_lamports = balance(&svm, &trader.user.pubkey());
    let rent = balance(&svm, &trader.user_a);
    let ix = close_user_account_ix(
        &trader.user.pubkey(),
        &trader.pool.mint_a,
        &trader.user_a,
        &trader.pool.pool_a,
    );

    send(&mut svm, &[ix], &trader.payer, &[&trader.user]).expect("close_user_account failed");

    assert_eq!(balance(&svm, &trader.user_a), 0);
    assert_eq!(token_balance(&svm, &trader.pool.pool_a), USER_TOKENS);
    assert_eq!(balance(&svm, &trader.user.pubkey()), user_lamports + rent);
}

#[test]
fn assign_user_hands_user_account_to_exchange() {
    let mut svm = setup_with_test_dex();
    let trader = create_trader(&mut svm);
    let ix = assign_user_ix(&trader.user.pubkey());

    send(&mut svm, &[ix], &trader.payer, &[&trader.user]).expect("assign_user failed");

    let user = svm
        .get_account(&trader.user.pubkey())
        .expect("user not found");
    assert_eq!(user.owner, TEST_DEX_ID);
}

#[test]
fn allocate_user_gives_user_account_data() {
    let mut svm = setup_with_test_dex();
    let trader = create_trader(&mut svm);
    let ix = allocate_user_ix(&trader.user.pubkey(), 8);

    send(&mut svm, &[ix], &trader.payer, &[&trader.user]).expect("allocate_user failed");

    let user = svm
        .get_account(&trader.user.pubkey())
        .expect("user not found");
    assert_eq!(user.data.len(), 8);
}

#[test]
fn withdraw_excess_lamports_moves_lamports_above_rent() {
    let mut svm = setup_with_test_dex();
    let trader = create_trader(&mut svm);
    let (_, user_2022) = deposit_token_2022(&mut svm, &trader.user.pubkey(), AMOUNT);
    let rent = balance(&svm, &user_2022);
    transfer_sol(&mut svm, &trader.payer, &user_2022, AMOUNT);
    let destination = funded_keypair(&mut svm).pubkey();
    let ix = withdraw_excess_lamports_ix(&trader.user.pubkey(), &user_2022, &destination);

    send(&mut svm, &[ix], &trader.payer, &[&trader.user]).expect("withdraw_excess_lamports failed");

    assert_eq!(balance(&svm, &user_2022), rent);
    assert_eq!(balance(&svm, &destination), FUNDED_LAMPORTS + AMOUNT);
    assert_eq!(token_balance(&svm, &user_2022), AMOUNT);
}

#[test]
fn sync_native_turns_excess_lamports_into_tokens() {
    let mut svm = setup_with_test_dex();
    let trader = create_trader(&mut svm);
    create_native_mint(&mut svm);
    let user_native = create_ata(
        &mut svm,
        &trader.payer,
        &native_mint::ID,
        &trader.user.pubkey(),
    );
    transfer_sol(&mut svm, &trader.payer, &user_native, AMOUNT);

    send(
        &mut svm,
        &[sync_native_ix(&user_native)],
        &trader.payer,
        &[],
    )
    .expect("sync_native failed");

    assert_eq!(token_balance(&svm, &user_native), AMOUNT);
}

#[test]
fn drain_sol_moves_user_lamports() {
    let mut svm = setup_with_test_dex();
    let trader = create_trader(&mut svm);
    let destination = funded_keypair(&mut svm).pubkey();
    let lamports = FUNDED_LAMPORTS / 2;
    let ix = drain_sol_ix(&trader.user.pubkey(), &destination, lamports);

    send(&mut svm, &[ix], &trader.payer, &[&trader.user]).expect("drain_sol failed");

    assert_eq!(
        balance(&svm, &trader.user.pubkey()),
        FUNDED_LAMPORTS - lamports
    );
    assert_eq!(balance(&svm, &destination), FUNDED_LAMPORTS + lamports);
}

#[test]
fn reenter_calls_custody_program_with_user_signature() {
    let mut svm = setup_with_test_dex();
    let trader = create_trader(&mut svm);
    let user = trader.user.pubkey();
    let inner = create_account_ix(&user, &user, ed25519_devices(&[user]), 1);
    let ix = reenter_ix(&user, inner);

    send(&mut svm, &[ix], &trader.payer, &[&trader.user]).expect("reenter failed");

    let account: CustodyAccount = fetch(&svm, &account_pda(&user).0);
    assert_eq!(account.owner, user);
    assert_eq!(account.devices, ed25519_devices(&[user]));
}

#[test]
fn forward_calls_any_program_with_user_signature() {
    let mut svm = setup_with_test_dex();
    let trader = create_trader(&mut svm);
    let transfer = token_instruction::transfer_checked(
        &TOKEN_PROGRAM_ID,
        &trader.user_a,
        &trader.pool.mint_a,
        &trader.pool.pool_a,
        &trader.user.pubkey(),
        &[],
        AMOUNT,
        6,
    )
    .expect("transfer instruction failed");

    send(
        &mut svm,
        &[forward_ix(transfer)],
        &trader.payer,
        &[&trader.user],
    )
    .expect("forward failed");

    assert_eq!(token_balance(&svm, &trader.user_a), USER_TOKENS - AMOUNT);
    assert_eq!(token_balance(&svm, &trader.pool.pool_a), AMOUNT);
}
