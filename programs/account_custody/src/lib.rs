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

//! Smart accounts for AI agents.
//!
//! Each user owns one permanent account: a vault address that anyone can
//! deposit SOL or tokens of SPL Token or Token-2022 to, controlled by up to
//! [`MAX_DEVICES`] devices, Solana keys or passkeys. Sensitive instructions
//! need a threshold of distinct devices to approve, while any one device
//! can stop agents and recover a grant vault's funds. Devices issue and
//! renew grants that let agent keys move one asset out of the vault within
//! a per call cap, a remaining cap that can refill every period, an expiry
//! and an optional recipient list. A token grant that lists programs is a call
//! grant instead: its agent key calls those programs with the grant's own
//! grant vault as signer, bounded by the same caps, and devices fund and
//! sweep that grant vault. Devices can also stake the vault's SOL in stake
//! accounts whose staker and withdrawer is the vault.

pub mod approval;
pub mod call;
pub mod constants;
pub mod errors;
pub mod instructions;
pub mod passkey;
pub mod state;
pub mod vault;

use anchor_lang::prelude::*;

pub use constants::*;
pub use errors::*;
pub use instructions::*;
pub use passkey::PasskeyApproval;
pub use state::*;

declare_id!("CcG6jJHBxDhy2VmHBCyM2LQVobA4vCUNyaZbefLZEXdH");

/// Instruction handlers of the account custody program.
#[program]
pub mod account_custody {
    use super::*;

    /// Creates the account of `owner` controlled by `devices`, needing
    /// `threshold` of them to approve sensitive instructions.
    pub fn create_account(
        ctx: Context<CreateAccount>,
        devices: Vec<Device>,
        threshold: u8,
    ) -> Result<()> {
        instructions::create_account::handle_create_account(ctx, devices, threshold)
    }

    /// Replaces the account's device list with `devices` and its threshold
    /// with `threshold`. Needs the current threshold of devices.
    pub fn set_devices(
        ctx: Context<SetDevices>,
        devices: Vec<Device>,
        threshold: u8,
        passkeys: Vec<PasskeyApproval>,
    ) -> Result<()> {
        instructions::set_devices::handle_set_devices(ctx, devices, threshold, passkeys)
    }

    /// Transfers `amount` lamports from the vault to any address. Needs the
    /// threshold of devices.
    pub fn withdraw_sol(
        ctx: Context<WithdrawSol>,
        amount: u64,
        passkeys: Vec<PasskeyApproval>,
    ) -> Result<()> {
        instructions::withdraw_sol::handle_withdraw_sol(ctx, amount, passkeys)
    }

    /// Transfers `amount` tokens from the vault token account to any token
    /// account of the same mint. Needs the threshold of devices.
    pub fn withdraw_token<'info>(
        ctx: Context<'info, WithdrawToken<'info>>,
        amount: u64,
        passkeys: Vec<PasskeyApproval>,
    ) -> Result<()> {
        instructions::withdraw_token::handle_withdraw_token(ctx, amount, passkeys)
    }

    /// Issues a grant that lets `params.grantee` spend one asset from the
    /// vault. Needs the threshold of devices.
    pub fn issue_grant(
        ctx: Context<IssueGrant>,
        params: IssueGrantParams,
        passkeys: Vec<PasskeyApproval>,
    ) -> Result<()> {
        instructions::issue_grant::handle_issue_grant(ctx, params, passkeys)
    }

    /// Renews a live grant of the account, expired or not, with the terms in
    /// `params`, its remaining cap set to `params.cap` and a new period
    /// starting now. Needs the threshold of devices.
    pub fn renew_grant(
        ctx: Context<RenewGrant>,
        params: RenewGrantParams,
        passkeys: Vec<PasskeyApproval>,
    ) -> Result<()> {
        instructions::renew_grant::handle_renew_grant(ctx, params, passkeys)
    }

    /// Closes a grant of the account, live or dead, and returns its rent to
    /// the vault. Any one device may sign.
    pub fn close_grant(ctx: Context<CloseGrant>, passkeys: Vec<PasskeyApproval>) -> Result<()> {
        instructions::close_grant::handle_close_grant(ctx, passkeys)
    }

    /// Revokes every grant of the account by raising its generation. Any
    /// one device may sign.
    pub fn revoke_all_grants(
        ctx: Context<RevokeAllGrants>,
        passkeys: Vec<PasskeyApproval>,
    ) -> Result<()> {
        instructions::revoke_all_grants::handle_revoke_all_grants(ctx, passkeys)
    }

    /// Transfers `amount` lamports from the vault to a system account under a
    /// SOL grant. Only the grantee may sign.
    pub fn spend_sol(ctx: Context<SpendSol>, amount: u64) -> Result<()> {
        instructions::spend_sol::handle_spend_sol(ctx, amount)
    }

    /// Transfers `amount` tokens from the vault token account to a token
    /// account of the same mint under a token grant. Only the grantee may sign.
    pub fn spend_token<'info>(ctx: Context<'info, SpendToken<'info>>, amount: u64) -> Result<()> {
        instructions::spend_token::handle_spend_token(ctx, amount)
    }

    /// Calls a program in the grant program list with `data` and the
    /// remaining accounts, with the grant vault as signer, and lowers the
    /// grant remaining cap, refilled first when a period has passed, by the
    /// net outflow of the grant's mint. Only the grantee may sign.
    pub fn call_with_grant<'info>(
        ctx: Context<'info, CallWithGrant<'info>>,
        data: Vec<u8>,
    ) -> Result<()> {
        instructions::call_with_grant::handle_call_with_grant(ctx, data)
    }

    /// Transfers `amount` tokens of the grant's mint from the vault token
    /// account to the grant vault token account, creating it if missing.
    /// Needs the threshold of devices.
    pub fn fund_grant<'info>(
        ctx: Context<'info, FundGrant<'info>>,
        amount: u64,
        passkeys: Vec<PasskeyApproval>,
    ) -> Result<()> {
        instructions::fund_grant::handle_fund_grant(ctx, amount, passkeys)
    }

    /// Moves every token of one mint and every lamport of the grant vault of
    /// grant `grant_id` to the vault, and closes the grant vault token
    /// account. Any one device may sign.
    pub fn sweep_grant_vault<'info>(
        ctx: Context<'info, SweepGrantVault<'info>>,
        grant_id: u64,
        passkeys: Vec<PasskeyApproval>,
    ) -> Result<()> {
        instructions::sweep_grant_vault::handle_sweep_grant_vault(ctx, grant_id, passkeys)
    }

    /// Calls any program with `data` and the remaining accounts, with the
    /// grant vault of grant `grant_id` as signer and no cap. Needs the
    /// threshold of devices.
    pub fn device_call<'info>(
        ctx: Context<'info, DeviceCall<'info>>,
        grant_id: u64,
        data: Vec<u8>,
        passkeys: Vec<PasskeyApproval>,
    ) -> Result<()> {
        instructions::device_call::handle_device_call(ctx, grant_id, data, passkeys)
    }

    /// Creates stake account `index` funded from the vault with `amount`
    /// lamports plus its rent exempt reserve, with the vault as staker and
    /// withdrawer, and delegates it to the vote account. Needs the
    /// threshold of devices.
    pub fn stake_sol(
        ctx: Context<StakeSol>,
        index: u32,
        amount: u64,
        passkeys: Vec<PasskeyApproval>,
    ) -> Result<()> {
        instructions::stake_sol::handle_stake_sol(ctx, index, amount, passkeys)
    }

    /// Deactivates stake account `index`. Needs the threshold of devices.
    pub fn deactivate_stake(
        ctx: Context<DeactivateStake>,
        index: u32,
        passkeys: Vec<PasskeyApproval>,
    ) -> Result<()> {
        instructions::deactivate_stake::handle_deactivate_stake(ctx, index, passkeys)
    }

    /// Transfers `amount` lamports from stake account `index` to the vault,
    /// closing it when every lamport leaves. Needs the threshold of devices.
    pub fn withdraw_stake(
        ctx: Context<WithdrawStake>,
        index: u32,
        amount: u64,
        passkeys: Vec<PasskeyApproval>,
    ) -> Result<()> {
        instructions::withdraw_stake::handle_withdraw_stake(ctx, index, amount, passkeys)
    }
}
