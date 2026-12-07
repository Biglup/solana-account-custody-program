# Security

The assets an account holds, the attackers it faces, each class of
attack with its mitigation and the tests that cover it, the trust
assumptions and the known limitations. Terms are defined in the
[overview](overview.md). The checks are listed in [Design](design.md).

Tests named below live in
[programs/account_custody/tests](../programs/account_custody/tests). The
tests named `attack_*` are in
[attacks.rs](../programs/account_custody/tests/attacks.rs). Each mounts
the attack as a real transaction and asserts that it fails and changes
nothing.

## Assets

- **Funds.** The SOL in the vault and the tokens in the vault's
  associated token accounts, the SOL in the vault's stake accounts, and
  what each grant vault holds: its lamports, its token accounts and
  positions it owns in other programs.
- **Authority.** The `CustodyAccount`: the device list, the threshold,
  the generation and the passkey nonce.
- **Grants.** Each `Grant` and its remaining cap.
- **Availability.** The devices' ability to withdraw and revoke, and
  each grantee's ability to spend within its grant.

## Attackers

- **A grantee** trying to move more than its grant allows, in total or
  within one period, another asset, to another recipient, after expiry
  or after revocation, or, under a call grant, to use a call to reach
  the vault, the vault's stake accounts or another grant's grant vault.
- **A holder of fewer devices than the threshold**, such as a thief of
  one device, trying to act as the account.
- **A relayer of passkey approvals**, such as a fee payer or anyone who
  sees a signed transaction, trying to reuse, alter or redirect an
  approval, or to place it among its own instructions.
- **An outsider** with no key, or with a key of another account.
- **A payer** acting in bad faith.

The threshold of devices is trusted with the whole account. It is not
an attacker in this model.

## Missing signer or authority

Attack. List a device, the owner or the grantee in an instruction
without its signature.

Mitigation. Every authority is a `Signer`, except a passkey device,
which approves as described in [Passkey approvals](#passkey-approvals).
An instruction with no approving device fails (`NotDevice`), and a
grantee must be the grant's `grantee` (`NotGrantee`). A removed device
loses its authority at once.

Tests: `attack_missing_signer_owner_on_create_account`,
`attack_missing_signer_device_on_set_devices`,
`attack_missing_signer_device_on_withdraw_sol`,
`attack_missing_signer_approver_on_withdraw_sol`,
`attack_missing_signer_device_on_withdraw_token`,
`attack_missing_signer_device_on_issue_grant`,
`attack_missing_signer_device_on_close_grant`,
`attack_missing_signer_device_on_revoke_all_grants`,
`attack_missing_signer_grantee_on_spend_sol`,
`attack_missing_signer_grantee_on_spend_token`, `rejects_stranger`,
`rejects_stranger_sol_withdrawal`, `rejects_stranger_token_withdrawal`,
`rejects_stranger_issuing_grant`, `rejects_stranger_renewing_grant`,
`rejects_stranger_closing_grant`,
`rejects_stranger_revoking_grants`, `rejects_stranger_spending_sol`,
`rejects_stranger_spending_tokens`, `rejects_device_spending_under_grant`,
`removed_device_loses_authority`, `removed_device_cannot_withdraw`, and
`rejects_stranger_calling`, `rejects_device_calling_under_grant`,
`rejects_stranger_funding_grant`, `rejects_stranger_sweeping`,
`rejects_stranger_device_call` in
[calls.rs](../programs/account_custody/tests/calls.rs), and
`rejects_stranger_staking` in
[staking.rs](../programs/account_custody/tests/staking.rs).

## Grant and account substitution

Attack. Pass another user's account, a forged account at an address the
attacker controls, or a grant of another account. Pass an account or a
grant with the right layout owned by another program. Pass a grant
where the account is expected, or the account where a grant is expected.

Mitigation. Anchor's `Account<T>` checks that the program owns the
account and that it carries the discriminator of `T`, so a grant
passed as an account, or an account passed as a grant, fails with
`AccountDiscriminatorMismatch`. The
`CustodyAccount` is also checked against its seeds, so the account
cannot be one the attacker placed elsewhere. A grant is checked with
`has_one = account`, which ties it to that account.

A grant is not checked against its seeds, and need not be. Only
`issue_grant` writes `Grant` data, and it always writes at the PDA of
the account's `next_grant_id`. A spend writes only `remaining`.
`renew_grant` writes only the caps, expiry, recipients and programs of a
grant that already passed these checks, never its `account` or `id`.
`close_grant` moves the rent out, assigns the account to the system
program and shrinks its data to zero, so a closed grant is no longer a
program owned `Grant`. Every program owned `Grant` therefore sits at its
derived address, its `account` field names the account it was issued
under, and its `id` is the id in its address, which fixes its grant
vault.

Tests: `attack_account_substitution_other_users_account`,
`attack_account_substitution_other_users_vault`,
`attack_account_substitution_fake_account_owned_by_another_program`,
`attack_grant_substitution_token_grant_of_another_account`,
`attack_grant_substitution_fake_grant_owned_by_another_program`,
`attack_type_confusion_grant_as_account_and_account_as_grant`, and
`rejects_grant_of_another_account` and
`rejects_renewing_grant_of_another_account` in
[grants.rs](../programs/account_custody/tests/grants.rs) and
[spend.rs](../programs/account_custody/tests/spend.rs).

## PDA spoofing

Attack. Pass a vault not derived from the account, a `CustodyAccount`
stored at an address not derived from its owner, or create a grant at
another account's grant address, at a keypair address, or at an id other
than the next one.

Mitigation. The vault and the `CustodyAccount` are checked against their
seeds and stored bumps. `issue_grant` creates the grant only at the PDA
of this account and its `next_grant_id`.

Tests: `attack_pda_spoofing_vault_not_derived`,
`attack_pda_spoofing_account_not_derived`,
`attack_pda_spoofing_grant_of_another_account_at_issue`,
`attack_pda_spoofing_grant_at_keypair_address`,
`rejects_grant_address_not_at_next_grant_id`.

## Token account substitution

Attack. Spend from a vault owned token account that is not the
associated one, from another vault's token account, or pass another
vault along with its token account. Pay a listed recipient through a
token account of another mint.

Mitigation. The source must be the associated token account of this
vault for the mint and token program. The destination must have the
same mint (`WrongMint`). The recipient of a token spend is the owner of
the destination token account. A token program other than the one that
owns the vault token account is refused
(`ConstraintAssociatedTokenTokenProgram`), so a Token-2022 mint cannot
be moved under SPL Token, nor the reverse. The token program checks
that the mint and both token accounts are its own.

Tests: `attack_token_substitution_source_not_vault_ata`,
`attack_token_substitution_source_and_vault_of_another_account`,
`attack_token_substitution_destination_of_another_mint_for_listed_recipient`,
`rejects_source_of_another_vault`, `rejects_token_destination_of_another_mint`,
`rejects_token_2022_mint_under_spl_token_program`,
`rejects_spl_token_mint_under_token_2022_program`,
`rejects_mint_not_matching_vault_token_account`,
`rejects_destination_of_another_mint`,
and `rejects_another_accounts_vault_token_account` in
[spend.rs](../programs/account_custody/tests/spend.rs) and
[withdraw.rs](../programs/account_custody/tests/withdraw.rs).

## Token-2022 extensions

Attack. Use a Token-2022 mint's transfer hook to act with the vault's
signature, to keep a refused transfer's cap spent, or to skip the hook
by leaving its accounts out. Spend a transfer fee mint so that more
leaves the vault than the caps allow.

Mitigation. Token-2022 passes the vault or grant vault to the hook as a
read only non signer, and every extra account as a non signer, so the
hook never holds their signature. A validation account that lists the
vault again as a writable signer does not change this: the hook still
gets it read only and unsigned, and the runtime refuses its transfer
out of the vault (`PrivilegeEscalation`). The program adds only the
accounts the hook's validation account lists. A hook that fails, or a
missing hook account (`IncorrectAccount` of the transfer hook
interface), fails the whole instruction, so nothing moves and the
lowered cap is rolled back. The caps count the amount passed to
`transfer_checked`, which is what leaves the vault; the fee comes out of
what the recipient receives. Calls measure the grant vault's net
outflow, fees included. See [Design](design.md#token-programs).

Tests: `attack_transfer_hook_lists_vault_as_signer`;
`withdraws_token_2022`, `withdraws_transfer_fee_token_less_fee`,
`withdraws_through_accepting_transfer_hook`,
`rejecting_transfer_hook_blocks_withdrawal`,
`rejects_hooked_withdrawal_without_hook_accounts` in
[withdraw.rs](../programs/account_custody/tests/withdraw.rs);
`spends_token_2022`, `transfer_fee_counts_against_cap_before_fee`,
`spends_through_accepting_transfer_hook`,
`rejecting_transfer_hook_blocks_spend`,
`rejects_hooked_spend_without_hook_accounts` in
[spend.rs](../programs/account_custody/tests/spend.rs);
`swap_token_2022_lowers_remaining_by_net_outflow`,
`rejects_token_2022_outflow_over_per_call_cap`,
`sweep_returns_token_2022_to_vault`,
`funds_and_sweeps_through_accepting_transfer_hook`,
`rejecting_transfer_hook_blocks_funding`,
`sweeps_transfer_fee_grant_vault_after_fees_are_harvested` in
[calls.rs](../programs/account_custody/tests/calls.rs). The hooks are
those of the test only `test_hook` program, which counts transfers,
refuses them, or tries to take lamports from the transfer authority.

## Program substitution

Attack. Pass a program posing as the system program or a token
program, so that it is invoked with the vault's or a grant vault's
signature. Call a program the grant does not list.

Mitigation. The system, associated token account and stake programs are
`Program<T>` accounts, and the token program is an
`Interface<TokenInterface>` account that must be SPL Token or
Token-2022. Anchor checks their ids. The vault signs only a system
transfer or the creation of a stake account, a token program
`transfer_checked`, and the stake program's delegate, deactivate and
withdraw of its own stake accounts, and no instruction lets a grantee or
a device make the vault call another program. Calls to other programs
are signed only by a grant vault. `call_with_grant` calls only an
executable program in the grant's `programs` (`ProgramNotAllowed`), and
`issue_grant` refuses the programs in `FORBIDDEN_PROGRAMS`.
`device_call` calls any program, at the request of the threshold of
devices.

Tests: `attack_program_substitution_fake_token_program`,
`attack_program_substitution_fake_system_program`, and
`rejects_program_not_in_list`, `transfer_grant_cannot_call`,
`rejects_listed_target_that_is_not_executable` in
[calls.rs](../programs/account_custody/tests/calls.rs) and
`rejects_every_forbidden_program` in
[grants.rs](../programs/account_custody/tests/grants.rs).

## Closed grant revival

Attack. Close a grant and spend it in the same transaction, or in a
later one. Refund the closed grant's rent so that the address holds
lamports again. Issue a new grant at the closed grant's id.

Mitigation. A closed grant is owned by the system program with no data,
so it fails Anchor's owner and initialization checks. Refunding rent
does not change its owner. `next_grant_id` only rises, so a closed id is
never issued again.

Tests: `attack_closed_grant_revival_same_transaction`,
`attack_closed_grant_revival_token_same_transaction`,
`attack_closed_grant_revival_token_later_transaction`,
`attack_closed_grant_revival_refunded_rent`,
`attack_closed_grant_revival_reissue_at_closed_id`, `rejects_closed_grant`.

## Grant bounds

Attack. Spend zero, more than the per call cap, more than the remaining
cap, after expiry, after `revoke_all_grants`, to a recipient not listed,
a grant of one asset as another, or SOL to an account owned by another
program.

Mitigation. `spend_sol` needs a SOL grant and `spend_token` a grant for
the same mint (`WrongAsset`). The destination of `spend_sol` must be a
system account (`AccountNotSystemOwned`). `Grant::spend` applies the
rest; see
[Design](design.md#instructions). A rejected spend changes nothing.

Tests: `rejects_zero_sol_amount`, `rejects_zero_token_amount`,
`rejects_sol_amount_over_per_call_cap`,
`rejects_token_amount_over_per_call_cap`,
`rejects_sol_amount_over_remaining`,
`spends_whole_sol_cap_over_several_calls`,
`spends_whole_token_cap_over_several_calls`, `spends_at_expiry`,
`rejects_expired_grant`, `rejects_expired_token_grant`,
`rejects_grant_after_revoke_all_grants`,
`rejects_token_grant_after_revoke_all_grants`,
`rejects_sol_recipient_not_listed`, `rejects_token_recipient_not_listed`,
`rejects_token_grant_spent_as_sol`, `rejects_sol_grant_spent_as_tokens`,
`rejects_token_grant_for_another_mint`,
`rejects_sol_destination_owned_by_another_program`, all in
[spend.rs](../programs/account_custody/tests/spend.rs).

The property tests in
[properties.rs](../programs/account_custody/tests/properties.rs) run
random caps and sequences of amounts. `total_spent_never_exceeds_cap`,
`no_spend_exceeds_per_call_cap` and `remaining_is_cap_minus_accepted`
check `Grant::spend` directly.
`spent_per_period_never_exceeds_cap` and
`remaining_is_cap_minus_spent_in_current_period` do the same for random
sequences of spends and waits under a grant that refills every random
period of at least `MIN_PERIOD`, from a random start.
`spend_sol_sequence_follows_rules` sends real `spend_sol` transactions
and checks that the vault and the remaining cap move by the accepted
total.

## Periodic reset

Attack. Under a grant with a period, spend more than the cap within one
period: spend the cap, then spend again before the period ends, or wait
several periods to collect several caps at once. Issue or renew a
grant with a negative period or a period of a few seconds, so that the
cap refills almost at every spend. Overflow the reset arithmetic.

Mitigation. `Grant::refill` sets `remaining` to `cap` only when
`now - last_reset` is at least `period`, and moves `last_reset` forward
by whole periods only, so each period starts no earlier than the last
one ended. Skipped periods add nothing: one refill always restores
exactly `cap`. Within one period the grantee moves at most `cap`, and
before the period ends a spend or call past it fails with
`CapExceeded`. The refill runs in `Grant::spend` and in
`call_with_grant` after the liveness and expiry checks and before the
caps. `issue_grant` and `renew_grant` accept a period of 0, which never
refills, or one of at least `MIN_PERIOD`, 60 seconds (`InvalidPeriod`).
The reset arithmetic is checked (`Overflow`).

Periods are aligned to the issue or renewal time, not sliding. A
grantee that spends the cap at the end of one period can spend the cap
again at the start of the next, so any span shorter than one period
that crosses a period boundary can see up to twice the cap. A device
that needs a tighter bound sets a smaller cap.

Tests: `refill_waits_for_whole_period`, `refill_at_exact_boundary`,
`refill_skips_whole_periods`, `refill_never_happens_with_zero_period`,
`refill_leaves_grant_unchanged_before_last_reset`,
`refill_does_not_raise_remaining_within_period`,
`spend_refills_before_cap_check`,
`check_terms_refuses_short_or_negative_period`,
`check_terms_accepts_zero_or_minimum_period` in
[state.rs](../programs/account_custody/src/state.rs);
`refills_sol_cap_after_period`, `rejects_sol_spend_before_period_ends`,
`refills_once_after_skipped_periods`,
`grant_without_period_never_refills`,
`refills_token_cap_after_period` in
[spend.rs](../programs/account_custody/tests/spend.rs);
`refills_call_cap_after_period`,
`rejects_call_outflow_before_period_ends` in
[calls.rs](../programs/account_custody/tests/calls.rs);
`rejects_period_shorter_than_minimum`,
`issues_grant_with_minimum_period`,
`rejects_renewal_with_period_shorter_than_minimum` in
[grants.rs](../programs/account_custody/tests/grants.rs); and
`spent_per_period_never_exceeds_cap`,
`remaining_is_cap_minus_spent_in_current_period` in
[properties.rs](../programs/account_custody/tests/properties.rs).

## Grant renewal

Attack. Renew a grant without being a device, renew another account's
grant, or revive a grant killed by `revoke_all_grants`. Renew a grant
with terms `issue_grant` would refuse, such as a forbidden program or an
expiry in the past. Renew a transfer grant into a call grant, or a call
grant into a transfer grant, or move a grant to another grantee or
asset.

Mitigation. `renew_grant` needs a device (`NotDevice`), the threshold
of devices (`NotEnoughApprovals`), a grant of this account
(`ConstraintHasOne`) and a grant under the account's current generation
(`GrantDead`), so a revocation is final. The new terms pass
the same `Grant::check_terms` as at issue. A non empty program list is
accepted only on a call grant and an empty one only on a transfer grant
(`GrantKindChanged`). The grantee and the mint are not parameters, so
they never change. A rejected renewal changes nothing.

A renewal sets `remaining` to the new cap, whatever the grantee spent
before, and starts a new period at the renewal. The new cap is what the
devices allow from the renewal on. Renewing a call grant, including an
expired one, lets the grantee reach whatever its grant vault still holds
again, under the new program list.

Tests, in [grants.rs](../programs/account_custody/tests/grants.rs):
`renew_extends_expiry_and_resets_remaining`, `renews_expired_grant`,
`renews_call_grant_with_other_programs`,
`rejects_stranger_renewing_grant`, `rejects_renewing_revoked_grant`,
`rejects_renewing_grant_of_another_account`,
`rejects_renewal_with_expiry_not_in_future`,
`rejects_renewal_with_period_shorter_than_minimum`,
`rejects_renewal_listing_forbidden_program`,
`rejects_renewal_turning_transfer_grant_into_call_grant`,
`rejects_renewal_turning_call_grant_into_transfer_grant`, and
`renew_grant_needs_threshold` in
[quorum.rs](../programs/account_custody/tests/quorum.rs).

## Calls

Attack. Under a call grant, call a listed program that takes more of the
grant's mint than the caps allow, takes lamports or another mint, or
changes a token account's owner, delegate or close authority. Assign the
grant vault to another program or allocate it data. Move lamports out of
a grant vault token account. Make the vault sign a call. Reach another
grant's grant vault, for example to withdraw a position another grant
opened. Spend a call grant with `spend_sol` or `spend_token`. Call back
into the program from the target, or make `device_call` call the
program itself with the grant vault as signer.

Mitigation. A call is signed only by the grant's own grant vault. The
vault never signs a call, so its funds and token accounts are out of
reach. A grant vault is derived from the account and the grant id, so
each grant signs for its own grant vault only, and a position owned by
one grant vault cannot be withdrawn under another grant. Around each
call `call_with_grant` checks the grant vault and its token accounts
among the forwarded accounts as listed in [Design](design.md#calls):
the grant vault and its token accounts must lose no lamports, keep
their owners and authorities, and lose no tokens other than a net
outflow of the grant's mint within both caps. `fund_grant` funds only
call grants (`NotCallGrant`), and a call grant cannot transfer
(`CallGrantCannotTransfer`). The runtime refuses reentry. It allows a
program to call itself, so `device_call` refuses this program as its
target (`CallToSelf`), and a grant can never list it.

The most a call grant puts at risk is everything its grant vault
holds, including positions it owns in other programs. Within that, a
call can move out the grant's mint within the caps and what a position
holds. Lamports and other mints in the checked accounts cannot leave.
What a grant vault holds was funded by the devices, brought in by
calls, opened by the devices with `device_call`, or sent by anyone.

A grant lists at most 4 distinct programs, only on a token grant, with
no recipients, and none of `FORBIDDEN_PROGRAMS`. `fund_grant` moves
tokens only from the vault's associated token account of the grant's
mint. A device sweeps a grant vault or calls with it at any time, even
after the grant is closed.

Tests, in [calls.rs](../programs/account_custody/tests/calls.rs):
`swap_lowers_remaining_by_net_outflow`,
`spends_whole_cap_over_several_swaps`, `allows_call_without_outflow`,
`rejects_outflow_over_per_call_cap`, `rejects_outflow_over_remaining`,
`rejects_revoked_grant`, `rejects_expired_grant`,
`call_cannot_reach_account_vault`, `call_grant_cannot_spend_tokens`,
`call_grant_cannot_spend_sol`, `rejects_reentry_from_called_program`,
`attack_cross_grant_position_withdrawal`, `rejects_funding_transfer_grant`,
`rejects_funding_with_another_mint`, `calls_at_expiry`,
`allows_any_listed_program`, `sol_grant_cannot_allow_calls`,
`funds_grant_vault_from_vault`, `funds_grant_vault_again`,
`funds_grant_vault_paid_by_separate_payer`,
`sweep_returns_both_mints_and_rent_to_vault`,
`sweeps_lamports_of_grant_vault`,
`sweeps_grant_vault_after_grant_is_closed`, `device_call_has_no_cap`,
`device_call_unwinds_position_of_grant`,
`rejects_device_call_to_this_program`. In
[grants.rs](../programs/account_custody/tests/grants.rs):
`rejects_too_many_programs`, `rejects_duplicate_programs`,
`rejects_programs_on_sol_grant`, `rejects_every_forbidden_program`,
`accepts_max_programs`, `rejects_recipients_on_call_grant`,
`rejects_renewal_listing_recipients_on_call_grant`.
In [attacks.rs](../programs/account_custody/tests/attacks.rs), each
having the grant vault sign a hostile test exchange instruction:
`attack_call_take_more_beyond_per_call_cap`,
`attack_call_take_more_beyond_remaining`, `attack_call_steal_other`,
`attack_call_approve_delegate`,
`attack_call_approve_delegate_token_2022`,
`attack_call_reapprove_delegate_higher`, `attack_call_set_owner`,
`attack_call_set_close_authority`, `attack_call_close_user_account`,
`attack_call_assign_user`, `attack_call_allocate_user`,
`attack_call_drain_sol`, `attack_call_reenter`,
`attack_call_readonly_token_account`,
`attack_call_terrible_rate_loses_at_most_cap`,
`attack_call_take_from_vault_or_other_grant_vault`,
`attack_call_router_forward_reaches_only_grant_vault`,
`attack_call_router_forward_bounded_by_caps`,
`attack_call_withdraw_excess_lamports_token_2022`,
`attack_call_sync_native_excess_lamports`,
`attack_call_cannot_touch_vault_stake`. In
[properties.rs](../programs/account_custody/tests/properties.rs),
`call_sequence_never_loses_more_than_cap` sends random sequences of
honest swaps and hostile calls and checks that the grant vault never
loses more of the grant's mint than the cap.

## Arithmetic

Attack. Spend `u64::MAX`. Use caps of `u64::MAX` to overdraw the vault
or its token account, or wrap the remaining cap. Wrap `next_grant_id`
to reuse a grant id. Wrap `generation` back to a value under which
revoked grants were issued.

Mitigation. The remaining cap is lowered with checked subtraction
(`CapExceeded`). `next_grant_id` and `generation` rise with checked
addition, and the periodic reset uses checked arithmetic (`Overflow`).
A spend never moves more than the vault holds: the system program or
the token program refuses the transfer, and the whole transaction, the
lowered cap included, is rolled back. For tokens the SPL Token program
fails with `InsufficientFunds`.

Tests: `attack_arithmetic_amount_u64_max`,
`attack_arithmetic_max_caps_cannot_overdraw_vault`,
`attack_arithmetic_max_caps_cannot_overdraw_token_vault`,
`attack_arithmetic_max_cap_does_not_wrap`,
`attack_arithmetic_next_grant_id_cannot_wrap`,
`attack_generation_wrap_revoke_at_max_generation`.

## Device list

Attack. Create an account for an owner that does not sign, or without
the owner among the devices. Create a second account for the same
owner. Remove every device, fill the list with one key, or exceed 8
devices. Set a threshold of 0, above the number of devices, or above
what one instruction can approve, such as 4 with only Ed25519 devices
or 2 with only passkeys. Set a threshold whose quorum, with the largest
arguments, needs a transaction larger than the 1232 bytes Solana
accepts, so that the account is locked.

Mitigation. The owner signs `create_account` and must be an Ed25519
device (`OwnerNotDevice`). The account is created with `init`, which
fails if it exists. Every device list holds 1 to 8 distinct devices
(`NoDevices`, `TooManyDevices`, `DuplicateDevice`), so an account always
keeps at least one device. The threshold is 1 to the approvals the
devices can give, one passkey device plus up to 3 Ed25519 devices, and
at most 3 (`InvalidThreshold`). An instruction carries at most one
passkey approval (`TooManyPasskeys`). With these bounds and at most 4
recipients or 4 programs per grant, never both
(`RecipientsNeedTransferGrant`), the costliest quorum, two Ed25519
signers, the first paying the fee, and one passkey with browser client
data, fits every instruction that needs the threshold in one legacy
transaction. A relayer fee payer, compute budget instructions, a cross
origin frame, a long origin, authenticator extensions or transfer hook
accounts can push the largest instructions over 1232 bytes. As a
version 0 transaction with a lookup table, under the realistic worst
cases of an Android app origin of 64 characters or a cross origin frame
with origin and top origin of 64 characters each, with compute budget
instructions, every instruction fits with either fee payer except:

- `set_devices` of 8 devices with a relayer in both cases, at 1277 and
  1355 bytes, and with a device paying in the cross origin frame, at
  1259 bytes;
- `issue_grant` of 4 recipients or programs with a relayer in both
  cases, at 1240 and 1318 bytes;
- `renew_grant` of 4 recipients or programs with a relayer in the cross
  origin frame, at 1250 bytes.

A client fits these by leaving out the compute budget instructions, 52
bytes, by having a device pay, 96 bytes, or by a shorter list, 32 bytes
per recipient or program and 33 or 34 per device; the table in
[Design](design.md#transaction-size) gives what fits each case. The
account is not locked: the approval's size depends only on the quorum,
at most two Ed25519 signers and one passkey, and the devices choose the
new list. From an account of 8 devices with a threshold of 3, under
either worst case, `set_devices` lowers the threshold to 1 keeping all
8 devices when a device pays and the compute budget instructions are
left out, and shrinks the list to 4 devices even with a relayer and
compute budget instructions, each within 1232 bytes.

Tests: `rejects_owner_not_among_devices`,
`rejects_second_account_for_same_owner`, `rejects_empty_devices`,
`rejects_too_many_devices`, `rejects_duplicate_devices`,
`attack_duplicate_devices_signer_fills_every_slot`;
`rejects_threshold_out_of_bounds_at_creation`,
`accepts_threshold_bounds_at_creation`,
`rejects_threshold_out_of_bounds_on_set_devices` in
[quorum.rs](../programs/account_custody/tests/quorum.rs);
`validate_devices_accepts_threshold_bounds`,
`validate_devices_refuses_threshold_out_of_bounds`,
`validate_devices_refuses_duplicate_passkey` in
[state.rs](../programs/account_custody/src/state.rs);
`browser_quorum_fits_legacy_transaction`,
`worst_case_quorum_runs_in_v0_transaction_with_lookup_table`,
`quorum_lowers_threshold_or_shrinks_maximal_device_list_in_one_transaction`
and `refuses_more_approvals_than_allowed` in
[passkeys.rs](../programs/account_custody/tests/passkeys.rs). The test
helpers that send legacy and version 0 transactions also assert that
each fits 1232 bytes.

## Device quorum

Attack. With one device of an account that needs two, withdraw, replace
the devices, issue, renew or fund a grant, or call with a grant vault.
Reach the threshold by passing the one device in several slots, by
adding a signer that is not a device, by listing another device without
its signature, or by passing approvals among the remaining accounts.

Mitigation. These instructions count the distinct devices among their
`device`, `second_device` and `third_device` signers and their passkey
approvals with `CustodyAccount::approvals`, and refuse fewer than the
threshold (`NotEnoughApprovals`) and no approval at all (`NotDevice`).
A device counts once whatever the slots or approvals it fills, a signer
that is not a device counts for nothing, and every slot is a `Signer`,
so a listed device must sign (`AccountNotSigner`). The remaining
accounts are never counted: they are forwarded to a transfer hook or a
called program.

Closing a grant, revoking every grant and sweeping a grant vault need
one device whatever the threshold, so a single device can always stop
agents and return a grant vault's funds to the vault. A thief of one
device can do the same. It cannot move funds out of the account, and
the threshold of devices issues new grants afterwards.

Tests, in [quorum.rs](../programs/account_custody/tests/quorum.rs):
`withdraw_sol_needs_two_of_three_devices`, `any_two_devices_approve`,
`third_device_slot_counts`, `duplicate_signer_counted_once`,
`non_device_signer_not_counted`, `stranger_in_device_slot_not_counted`,
`strangers_alone_give_no_approval`,
`approving_devices_act_without_device_slot`,
`withdraw_token_needs_threshold`, `set_devices_needs_threshold`,
`lowered_threshold_lets_one_device_act`, `issue_grant_needs_threshold`,
`renew_grant_needs_threshold`, `fund_grant_needs_threshold`,
`device_call_needs_threshold`,
`one_device_closes_grant_under_threshold`,
`one_device_revokes_all_grants_under_threshold`,
`one_device_sweeps_grant_vault_under_threshold`;
`attack_missing_signer_approver_on_withdraw_sol`; and
`approvals_count_duplicate_device_once`,
`approvals_ignore_non_devices`, `approvals_count_distinct_devices`,
`approvals_count_passkeys_with_signers` in
[state.rs](../programs/account_custody/src/state.rs); and
`stake_instructions_need_threshold` in
[staking.rs](../programs/account_custody/tests/staking.rs).

## Passkey approvals

A passkey approval is data in the instruction, not a transaction
signature, so anyone who handles the transaction can try to reuse or
alter it. The checks are listed in [Design](design.md#passkeys). Each
attack, its mitigation and its test, in
[passkeys.rs](../programs/account_custody/tests/passkeys.rs):

- **Change the action.** Submit an approval signed for one amount with
  another. The challenge hashes the instruction data, so it no longer
  matches (`PasskeyChallengeMismatch`). Test: `refuses_wrong_challenge`.
- **Change the accounts.** Submit an approval signed for one destination
  with another, or with an account's signer or writable flag changed.
  The challenge hashes every account key of the instruction with its
  flags as the instructions sysvar shows them
  (`PasskeyChallengeMismatch`). Tests: `refuses_changed_accounts`,
  `refuses_changed_account_flags`.
- **Use it on another account.** Submit an approval for one account on
  another account that has the same passkey device. The challenge hashes
  the account key (`PasskeyChallengeMismatch`). Test:
  `refuses_approval_for_another_account`.
- **Use it on another instruction.** Submit an approval signed for one
  instruction to another with the same accounts and argument layout.
  The challenge hashes the instruction data, discriminator included
  (`PasskeyChallengeMismatch`). Test:
  `refuses_approval_for_another_instruction_of_same_layout`.
- **Replay it.** Send an approved transaction again, or the approved
  instruction twice in one transaction. The first raised the account's
  nonce, which the challenge hashes (`PasskeyChallengeMismatch`). A
  second instruction in the same transaction needs its own approval at
  the next nonce. Tests: `refuses_replayed_nonce`,
  `refuses_same_approval_twice_in_one_transaction`,
  `two_approved_instructions_use_consecutive_nonces`.
- **Keep it for later.** Hold an approval whose transaction failed or
  was never sent, and submit it much later, when the user no longer
  wants the action. The challenge hashes `valid_until`, which must not
  have passed (`PasskeyExpired`) and may be at most 600 seconds ahead of
  the cluster clock (`PasskeyValidityTooLong`), so an approval is usable
  for at most 600 seconds. Landing any instruction approved by a passkey
  also raises the nonce and voids every pending approval. Tests:
  `refuses_expired_approval`, `refuses_approval_valid_for_too_long`,
  `accepts_approval_at_validity_bounds`.
- **Leave out the signature check.** Point the approval at an
  instruction that is not a secp256r1 signature verification, or at
  none. The program refuses it (`PasskeyPrecompileMissing`). Test:
  `refuses_missing_precompile`.
- **Verify another key.** Include a secp256r1 instruction that verifies
  the message signed by another key. The approval names no key: the
  approving device is the key the secp256r1 instruction verifies, so a
  signature by a key outside the device list is refused (`NotDevice`).
  Test: `refuses_non_device_passkey`.
- **Verify data the program does not read.** Point the secp256r1
  instruction's message, key or signature offsets at another
  instruction. The program reads them only from the secp256r1
  instruction itself, so it refuses any offset into another instruction
  and any instruction that verifies more or fewer than one signature
  (`PasskeyPrecompileInvalid`). An index of `u16::MAX` and the
  instruction's own index both name the instruction itself, and it may
  come before or after the approved instruction. Tests:
  `refuses_message_offsets_into_another_instruction`,
  `refuses_precompile_verifying_two_signatures`,
  `accepts_precompile_naming_itself_either_way`,
  `accepts_precompile_after_instruction`; and
  `signed_key_and_message_reads_own_data`,
  `signed_key_and_message_refuses_other_instruction_or_count` in
  [passkey.rs](../programs/account_custody/src/passkey.rs).
- **Forge the signature.** The runtime refuses a transaction whose
  secp256r1 instruction does not verify. Test:
  `runtime_refuses_forged_signature`.
- **Skip the user.** Use an assertion made without user presence. The
  user present flag must be set (`PasskeyUserNotPresent`). Test:
  `refuses_user_present_flag_unset`.
- **Alter the authenticator data.** Set the user present flag after
  signing. The program reads the authenticator data only from the
  verified message, all but its last 32 bytes, so a changed flag makes
  the signature fail and the runtime refuses the transaction. Too short
  authenticator data is refused (`PasskeyUserNotPresent`), down to a
  signed message of the client data hash alone, with no authenticator
  data at all. Tests:
  `runtime_refuses_authenticator_data_changed_after_signing`,
  `refuses_short_authenticator_data`,
  `refuses_message_of_client_data_hash_only`.
- **Alter the client data.** Submit client data other than the signed
  one, such as another origin. The last 32 bytes of the verified message
  must be its SHA-256, and a message shorter than that is refused
  (`PasskeyMessageMismatch`). Tests:
  `refuses_client_data_changed_after_signing`,
  `refuses_message_shorter_than_client_data_hash`.
- **Reuse another WebAuthn signature.** Submit a registration or any
  client data that is not an assertion. The `type` must be
  `webauthn.get` (`PasskeyClientDataInvalid`). Test:
  `refuses_registration_client_data`.
- **Confuse the parser.** Repeat a field, escape a quote, add
  whitespace or cut the value short, so that two readers see different
  challenges. The reader reads only `type` and `challenge` and refuses
  each of these forms of them (`PasskeyClientDataInvalid`). The rest of
  the client data is not checked.
  Tests: `string_field_reads_type_and_challenge`,
  `string_field_refuses_ambiguous_json`,
  `string_field_ignores_escaped_key_in_value` in
  [passkey.rs](../programs/account_custody/src/passkey.rs).
- **Use a passkey that is not a device.** A valid approval by a passkey
  outside the device list, the key its secp256r1 instruction verifies, is
  refused (`NotDevice`). Test: `refuses_non_device_passkey`.
- **Count one passkey twice.** List the same approval twice, both
  pointing at one secp256r1 instruction. An instruction carries at most
  one passkey approval (`TooManyPasskeys`), and a device counts once
  whatever it approves. Tests: `refuses_more_approvals_than_allowed`;
  `approvals_count_passkeys_with_signers` in
  [state.rs](../programs/account_custody/src/state.rs).
- **Call through another program.** Wrap the approved instruction in a
  call from another program, which the instructions sysvar would not
  show. The program must run at the transaction's top level, with a
  stack height of `TRANSACTION_LEVEL_STACK_HEIGHT`, and the instruction
  the sysvar shows as current must be one of this program
  (`PasskeyNotTopLevel`). The runtime refuses reentry from another
  program, and `device_call` refuses to call this program
  (`CallToSelf`). Tests: `refuses_passkey_through_another_program`,
  `rejects_device_call_to_this_program` in
  [calls.rs](../programs/account_custody/tests/calls.rs).
- **Strip or pad the approvals.** Data that does not end with the
  `passkeys` argument it carries is refused
  (`PasskeyChallengeMismatch`). Tests:
  `challenge_hashes_domain_account_nonce_validity_accounts_flags_and_stripped_data`,
  `challenge_changes_with_nonce_validity_accounts_and_flags`,
  `challenge_matches_test_vector`,
  `challenge_refuses_data_without_passkeys_suffix` in
  [passkey.rs](../programs/account_custody/src/passkey.rs).

Passkeys count toward the threshold with Ed25519 devices, alone or
together, and any one passkey device can still close grants, revoke
every grant and sweep a grant vault. Tests:
`passkey_approves_withdraw_sol`, `passkey_approves_withdraw_token`,
`passkey_approves_issue_grant`, `passkey_approves_device_call`,
`passkey_approves_stake_sol`,
`passkey_alone_controls_account`, `passkey_and_signer_reach_threshold`,
`passkey_alone_misses_threshold`,
`passkey_revokes_all_grants_under_threshold`,
`signer_approval_leaves_nonce`.

## Staking

Attack. Stake, deactivate or withdraw the vault's stake without the
threshold of devices. Deactivate or withdraw another account's stake
account, or another index of the same account. Withdraw stake to an
address other than the vault, or before it has cooled down. Create a
stake account over one already in use. Under a call grant, make a
listed program call the stake program to withdraw, deactivate,
redelegate or reauthorize a stake account of the vault.

Mitigation. `stake_sol`, `deactivate_stake` and `withdraw_stake` need
the threshold of devices (`NotEnoughApprovals`). The stake account is
checked against the seeds of this account and the given index
(`ConstraintSeeds`), and against the stake program as owner. The vault
is the stake account's only staker and withdrawer, and `withdraw_stake`
withdraws only to the vault. The stake program refuses to withdraw stake
that is active or cooling down (`InsufficientFunds`), and the system
program refuses to allocate a stake account at an address in use
(`AccountAlreadyInUse`). Lamports sent to an unused address do not block
its index: the vault pays only what the stake account lacks, and the
lamports already there are staked with it. Anyone can deactivate a
delinquent stake with the stake program's `DeactivateDelinquent` once
its vote account has missed votes for 5 epochs, which stops its rewards
but cannot move its SOL. A call is signed only by a grant vault, never
by the vault, so the stake program refuses a call's withdraw,
deactivate, delegate or authorize of the vault's stake account
(`MissingRequiredSignature`), whether the call names the vault as
authority without its signature or the grant vault in its place. A grant
also cannot list the stake program, the vote program, the config program
or the stake config account (`ForbiddenProgram`).

Tests, in [staking.rs](../programs/account_custody/tests/staking.rs):
`stakes_deactivates_and_withdraws_back_to_vault`,
`partial_withdrawal_keeps_stake_account`,
`reuses_index_after_full_withdrawal`, `rejects_index_in_use`,
`stakes_at_prefunded_index`,
`rejects_stake_leaving_vault_below_rent_exemption`,
`stake_instructions_need_threshold`, `rejects_stranger_staking`,
`rejects_stake_account_of_another_index`,
`rejects_stake_account_of_another_account`,
`rejects_withdrawal_before_deactivation`; and
`attack_call_cannot_touch_vault_stake`,
`rejects_every_forbidden_program` in
[grants.rs](../programs/account_custody/tests/grants.rs).

## Payer

Attack. A payer pays for a creation, an issue or a spend and tries to
gain authority from it.

Mitigation. The payer is only charged. No check reads it. A grantee can
spend with another key paying the fee.

Tests: `creates_account_paid_by_separate_payer`,
`issues_grant_with_every_field`, `separate_fee_payer_pays_for_grantee`.

## Trust assumptions

- **The program upgrade authority.** Whoever holds it can replace the
  program for every account at once, and the new code can sign for
  every vault. The rules hold only while the deployed code is this
  code. A deployment should make the program immutable or hold the
  upgrade authority under a multisig, and users should check which.
  [Deploy](deploy.md) shows how, and how to check that the deployed
  binary is this code. The test programs `test_dex` and `test_hook`
  are never deployed: `scripts/deploy.sh` deploys only
  `account_custody`, and `scripts/deploy-check.sh`, which it runs
  first and Anchor.toml runs before `anchor deploy`, refuses any
  deploy that names a test program or does not name
  `account_custody`, and any `anchor test` that would deploy. Tests:
  `deploy_check_refuses_test_programs`,
  `deploy_check_refuses_workspace_deploys`,
  `deploy_hook_refuses_anchor_test`,
  `deploy_script_checks_before_deploying`,
  `anchor_toml_guards_deploys`.
- **Devices.** The threshold of devices has full authority. With a
  threshold of 1, a stolen device can withdraw everything and remove
  the other devices. With a higher threshold, a stolen device can only
  close grants, revoke every grant and sweep grant vaults back to the
  vault. Protecting device keys is the user's concern.
- **Passkey origins.** The program does not check the relying party id
  hash, the origin or the user verified flag. A passkey signs whatever
  challenge a page of its relying party id asks for, and every
  subdomain of that id, and every related origin it allows, can ask.
  All of them and their code are trusted with the passkey's approvals,
  so a passkey device should use a relying party id dedicated to the
  wallet. The user present flag shows only that a user touched the
  authenticator, not that they read the action or proved who they are.
  Clients should request user verification.
- **Grantees.** A grantee is trusted up to its grant's bounds, and only
  while the grant is live and unexpired.
- **Listed programs.** The devices that issue a call grant listing a
  program trust it with what the grant vault holds. The checks bound
  what a call takes from the grant vault's token accounts, not what the
  program does with a position the grant vault owns. They also do not
  check the price: a listed program is trusted not to trade at a bad
  rate, and within the caps it can return less than a fair amount.
- **The runtime.** The program relies on the Solana runtime for
  signatures, including the secp256r1 signature verification of passkey
  assertions, the instructions sysvar, the stack height, account
  ownership, the clock and the system, SPL Token, Token-2022 and stake
  programs. Passkey devices need a cluster where the secp256r1
  precompile is active.
- **Vote accounts.** The devices choose the vote account a stake is
  delegated to. Its validator's commission and performance decide the
  rewards, and the program does not check them. If the validator is
  delinquent, missing votes for 5 epochs, anyone can deactivate the
  stake, which then stops earning; its SOL stays withdrawable only to
  the vault.
- **Mint authorities.** A Token-2022 mint's permanent delegate can move
  the tokens of the vault and of every grant vault, and a mint's freeze
  authority can freeze their token accounts, whatever the grants say.
  A transfer hook can refuse every transfer of its mint, and a transfer
  fee authority can change both the fee's basis points and its maximum
  fee, effective two epochs after the change. The program cannot
  remove these powers. Users should check a mint before holding it.

## Known limitations

- **Unaudited.** The program has no independent audit.
- **Revocation races.** A spend that lands before a revoke or a close
  stands. Once the revoke lands, every later spend under an older grant
  fails.
- **Expiry and periods use the cluster clock.** `expires_at` and the
  periodic reset are compared with the `Clock` sysvar's unix timestamp,
  not wall time.
- **Periods are aligned, not sliding.** A grantee can spend the cap at
  the end of one period and again at the start of the next, up to twice
  the cap within a span shorter than one period.
- **Rent is not returned to the payer.** Closing a grant moves its rent
  to the vault. The `CustodyAccount` is never closed, so its rent stays
  locked. Sweeping a grant vault token account moves its rent to the
  vault, not to the payer of `fund_grant`.
- **Dead grants stay on chain** until a device closes them.
- **Losing devices can lock the account.** When fewer devices than the
  threshold remain, nothing can withdraw, change the devices or issue
  grants again. Any remaining device can still revoke and sweep.
- **At most 3 approvals, one of them a passkey.** An instruction
  carries three device slots and one passkey approval, so the threshold
  is at most 3. An account of passkeys only has a threshold of 1, so any
  one of its passkeys controls it, and a quorum of 2 or 3 needs Ed25519
  devices beside one passkey.
- **Passkey approvals are used in order.** Every instruction approved by
  a passkey raises the nonce, so of two transactions approved at the
  same nonce only the first lands, and the second must be approved
  again.
- **Passkey approvals are large.** Each carries its client data and a
  secp256r1 instruction with the signature, the key and the signed
  message, about 480 bytes in all with Chrome's client data. Under
  browser conditions a legacy transaction leaves 97 bytes for
  `stake_sol`, 100 for `fund_grant` and 106 for `issue_grant`. Clients
  should use a version 0 transaction with a lookup table. Under the
  realistic worst cases, an Android app origin or a cross origin frame,
  with compute budget instructions, it leaves `withdraw_sol`,
  `withdraw_token`, `fund_grant`, `device_call` and the staking
  instructions at least 119 bytes with either fee payer, at 2 bytes per
  further account. `set_devices` of 8 devices with a relayer, or in a
  cross origin frame with any fee payer, `issue_grant` of 4 recipients
  or programs with a relayer, and `renew_grant` of 4 with a relayer in a
  cross origin frame do not fit, and a client must leave out the compute
  budget instructions, have a device pay or send a shorter list; see
  [Design](design.md#transaction-size).
- **The fee payer must be funded.** A quorum's fee payer must hold SOL.
  A device key on a hardware wallet often holds none, and a relayer
  that pays instead adds 96 bytes to the transaction.
- **Passkey approvals expire.** An approval is usable for at most 600
  seconds, measured by the cluster clock, which can lag wall time. A
  quorum that takes longer to gather must ask the passkey again.
- **The owner is a Solana key.** The account address derives from an
  Ed25519 owner key that signs the creation. A user with passkeys only
  needs such a key once, and the devices can then remove it.
- **The owner key fixes the address.** It can create only one account,
  even after the devices remove it. Other devices need the owner's public
  key to derive the account address.
- **Stranded tokens.** The program moves the vault's tokens only from
  its associated token account of the mint under the mint's token
  program. Tokens sent to another token account owned by the vault
  cannot be moved by the program. A grant vault's other token accounts
  and positions can be moved by the devices with `device_call`, which
  needs the threshold.
- **Positions are not checked.** A call checks only the grant vault and
  its SPL Token and Token-2022 accounts among the forwarded accounts.
  The grantee can move what a position owned by the grant vault holds,
  through any listed program that allows it. This includes positions
  the devices opened with `device_call`, and any yield a position earned.
- **Anyone can send to a grant vault.** Anyone can send tokens or
  lamports to a grant vault. Tokens of the grant's mint sent there can
  be spent by its grantee within the caps, like funded tokens.
- **Sweeping needs token accounts.** `sweep_grant_vault` closes one
  grant vault token account per call and needs the vault's associated
  token account for the mint to exist; it does not create it. A grant
  vault holding lamports and no token account is swept with
  `device_call`, through a system program transfer.
- **Transaction size.** A transaction is at most 1232 bytes and can
  lock a bounded number of accounts. Every account a call forwards is
  listed in the transaction, so aggregator routes through many accounts
  need address lookup tables, and some may not fit.
- **Relayers order passkey approvals.** A passkey approval binds its
  instruction, not the rest of the transaction or when it lands.
  Whoever submits it, such as a relayer that pays the fee, chooses the
  instructions before and after it and may hold it until its
  `valid_until`, up to `MAX_APPROVAL_AGE`, 600 seconds. A passkey
  approved `device_call` that trades can therefore be sandwiched, or
  sent after the price moved. Users should put slippage or minimum
  output bounds in the call data, which the challenge covers, so that
  the call fails at a worse price.
- **Passkey approved instructions can be copied.** Anyone who sees a
  transaction approved by passkeys alone can copy the approved
  instruction into their own transaction and land it first; the action
  is exactly what was approved, but the user's transaction then fails.
- **Token-2022 extension state is not checked.** A call can change the
  extension state of a grant vault's Token-2022 account, such as its
  required memo or confidential transfer configuration. The checks do
  not read it. It has no effect on the grant's cap.
- **No confidential transfers.** The program moves only public token
  balances. Confidential balances of a vault or grant vault token
  account cannot be moved by the program.
- **Some Token-2022 extensions block transfers.** A destination token
  account that requires memos refuses `spend_token` and
  `withdraw_token`, which send no memo. A paused mint, or a mint whose
  default account state is frozen, can block the vault's tokens like a
  freeze authority.
- **Withheld transfer fees block a sweep.** A grant vault token account
  of a transfer fee mint holds the fees withheld when it was funded.
  `sweep_grant_vault` fails with `AccountHasWithheldTransferFees` until
  anyone harvests them to the mint. Test:
  `sweeps_transfer_fee_grant_vault_after_fees_are_harvested`.
- **Native SOL token accounts.** A call that syncs a grant vault's
  native SOL account turns lamports into tokens, which the checks count
  as lamports leaving, so the call is refused.
- **SOL spends go to system accounts.** `spend_sol` refuses a
  destination owned by another program. `withdraw_sol` accepts any
  address.
- **The vault is subject to rent.** It is a system account with no data.
  The runtime refuses a `spend_sol`, `withdraw_sol` or `stake_sol` that
  would leave it above 0 but below the rent exempt minimum
  (`InsufficientFundsForRent`). Emptying it to exactly 0 is allowed. A
  transfer that would leave a new destination below the rent exempt
  minimum is refused the same way. Grantees and devices must size SOL
  transfers to fit. Tests:
  `rejects_sol_spend_leaving_vault_below_rent_exemption`,
  `rejects_sol_spend_below_rent_exemption_to_new_address`,
  `withdraws_whole_vault_balance`,
  `rejects_withdrawal_leaving_vault_below_rent_exemption`,
  `rejects_withdrawal_below_rent_exemption_to_new_address`,
  `rejects_stake_leaving_vault_below_rent_exemption`.
- **Stake follows the stake program.** Stake activates and cools down
  over epochs, under the stake program's rules, and earns or loses what
  the stake program and the chosen validator decide. SOL in a stake
  account cannot be spent or granted until it is withdrawn to the
  vault.
- **The mint is not checked at issue.** `issue_grant` accepts any key as
  the mint. A grant for a key that is not a mint of SPL Token or
  Token-2022 can never be spent.
