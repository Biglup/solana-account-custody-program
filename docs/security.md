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
  associated token accounts.
- **Authority.** The `CustodyAccount`: the device list and the
  generation.
- **Grants.** Each `Grant` and its remaining cap.
- **Availability.** The devices' ability to withdraw and revoke, and
  each grantee's ability to spend within its grant.

## Attackers

- **A grantee** trying to move more than its grant allows, another
  asset, to another recipient, after expiry or after revocation.
- **An outsider** with no key, or with a key of another account.
- **A payer** acting in bad faith.

A device is trusted with the whole account. It is not an attacker in
this model.

## Missing signer or authority

Attack. List a device, the owner or the grantee in an instruction
without its signature.

Mitigation. Every authority is a `Signer`. A device must also be in the
account's device list (`NotDevice`), and a grantee must be the grant's
`grantee` (`NotGrantee`). A removed device loses its authority at once.

Tests: `attack_missing_signer_owner_on_create_account`,
`attack_missing_signer_device_on_set_devices`,
`attack_missing_signer_device_on_withdraw_sol`,
`attack_missing_signer_device_on_withdraw_token`,
`attack_missing_signer_device_on_issue_grant`,
`attack_missing_signer_device_on_close_grant`,
`attack_missing_signer_device_on_revoke_all_grants`,
`attack_missing_signer_grantee_on_spend_sol`,
`attack_missing_signer_grantee_on_spend_token`, `rejects_stranger`,
`rejects_stranger_sol_withdrawal`, `rejects_stranger_token_withdrawal`,
`rejects_stranger_issuing_grant`, `rejects_stranger_closing_grant`,
`rejects_stranger_revoking_grants`, `rejects_stranger_spending_sol`,
`rejects_stranger_spending_tokens`, `rejects_device_spending_under_grant`,
`removed_device_loses_authority`, `removed_device_cannot_withdraw`.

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
`close_grant` moves the rent out, assigns the account to the system
program and shrinks its data to zero, so a closed grant is no longer a
program owned `Grant`. Every program owned `Grant` therefore sits at its
derived address, and its `account` field names the account it was
issued under.

Tests: `attack_account_substitution_other_users_account`,
`attack_account_substitution_other_users_vault`,
`attack_account_substitution_fake_account_owned_by_another_program`,
`attack_grant_substitution_token_grant_of_another_account`,
`attack_grant_substitution_fake_grant_owned_by_another_program`,
`attack_type_confusion_grant_as_account_and_account_as_grant`, and
`rejects_grant_of_another_account` in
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
token account of another mint. Pass a Token-2022 mint and token
accounts.

Mitigation. The source must be the associated token account of this
vault for the mint. The destination must have the same mint
(`WrongMint`). The recipient of a token spend is the owner of the
destination token account. The mint and token accounts must be owned by
the SPL Token program, so a Token-2022 mint fails with
`AccountOwnedByWrongProgram`.

Tests: `attack_token_substitution_source_not_vault_ata`,
`attack_token_substitution_source_and_vault_of_another_account`,
`attack_token_substitution_destination_of_another_mint_for_listed_recipient`,
`rejects_source_of_another_vault`, `rejects_token_destination_of_another_mint`,
`rejects_mint_not_matching_vault_token_account`,
`rejects_destination_of_another_mint`,
`rejects_another_accounts_vault_token_account`, and
`rejects_token_2022_mint` in
[spend.rs](../programs/account_custody/tests/spend.rs) and
[withdraw.rs](../programs/account_custody/tests/withdraw.rs).

## Program substitution

Attack. Pass a program posing as the system program or the SPL Token
program, so that it is invoked with the vault's signature.

Mitigation. Both are `Program<T>` accounts, and Anchor checks their ids.
The vault signs only a system transfer or an SPL Token
`transfer_checked`. No instruction lets a grantee or a device make the
vault call another program.

Tests: `attack_program_substitution_fake_token_program`,
`attack_program_substitution_fake_system_program`.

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
check `Grant::spend` directly. `spend_sol_sequence_follows_rules` sends
real `spend_sol` transactions and checks that the vault and the
remaining cap move by the accepted total.

## Arithmetic

Attack. Spend `u64::MAX`. Use caps of `u64::MAX` to overdraw the vault
or its token account, or wrap the remaining cap. Wrap `next_grant_id`
to reuse a grant id. Wrap `generation` back to a value under which
revoked grants were issued.

Mitigation. The remaining cap is lowered with checked subtraction
(`CapExceeded`). `next_grant_id` and `generation` rise with checked
addition (`Overflow`). A spend never moves more than the vault holds:
the system program or the token program refuses the transfer, and the
whole transaction, the lowered cap included, is rolled back. For tokens
the SPL Token program fails with `InsufficientFunds`.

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
devices.

Mitigation. The owner signs `create_account` and must be a device
(`OwnerNotDevice`). The account is created with `init`, which fails if
it exists. Every device list holds 1 to 8 distinct keys (`NoDevices`,
`TooManyDevices`, `DuplicateDevice`), so an account always keeps at
least one device.

Tests: `rejects_owner_not_among_devices`,
`rejects_second_account_for_same_owner`, `rejects_empty_devices`,
`rejects_too_many_devices`, `rejects_duplicate_devices`,
`attack_duplicate_devices_signer_fills_every_slot`.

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
- **Devices.** Any one device has full authority. A stolen device can
  withdraw everything and remove the other devices. Protecting device
  keys is the user's concern.
- **Grantees.** A grantee is trusted up to its grant's bounds, and only
  while the grant is live and unexpired.
- **The runtime.** The program relies on the Solana runtime for
  signatures, account ownership, the clock and the system and SPL Token
  programs.

## Known limitations

- **Unaudited.** The program has no independent audit.
- **Revocation races.** A spend that lands before a revoke or a close
  stands. Once the revoke lands, every later spend under an older grant
  fails.
- **Expiry uses the cluster clock.** `expires_at` is compared with the
  `Clock` sysvar's unix timestamp, not wall time.
- **Rent is not returned to the payer.** Closing a grant moves its rent
  to the vault. The `CustodyAccount` is never closed, so its rent stays
  locked.
- **Dead grants stay on chain** until a device closes them.
- **The owner key fixes the address.** It can create only one account,
  even after a device removes it. Other devices need the owner's public
  key to derive the account address.
- **Stranded tokens.** The program moves tokens only from the vault's
  associated token account of an SPL Token mint. Tokens sent to another
  token account owned by the vault, or to a Token-2022 account, cannot
  be moved by the program.
- **SOL spends go to system accounts.** `spend_sol` refuses a
  destination owned by another program. `withdraw_sol` accepts any
  address.
- **The vault is subject to rent.** It is a system account with no
  data. The runtime refuses a `spend_sol` or `withdraw_sol` that would
  leave it above 0 but below the rent exempt minimum
  (`InsufficientFundsForRent`). Emptying it to exactly 0 is allowed. A
  transfer that would leave a new destination below the rent exempt
  minimum is refused the same way. Grantees and devices must size SOL
  transfers to fit. Tests:
  `rejects_sol_spend_leaving_vault_below_rent_exemption`,
  `rejects_sol_spend_below_rent_exemption_to_new_address`,
  `withdraws_whole_vault_balance`,
  `rejects_withdrawal_leaving_vault_below_rent_exemption`,
  `rejects_withdrawal_below_rent_exemption_to_new_address`.
- **No in-place renewal.** A device closes a grant and issues a new one.
- **The mint is not checked at issue.** `issue_grant` accepts any key as
  the mint. A grant for a key that is not an SPL Token mint can never be
  spent.
