# 1. A custom program rather than existing ones

- Status: Accepted, amended by [0002](0002-contract-calls-through-grant-vaults.md)
- Date: December 2026

## Context and Problem

An account needs two kinds of key. Devices hold full authority over the
account. Agents spend under grants. Each grant lets one grantee key move
one asset, SOL or one SPL mint, out of the vault, bounded by a per call
cap, a remaining cap, an expiry and a recipient list. Any device closes
one grant, or revokes every grant at once. An agent can only transfer;
it can never make the vault call another program.

Solana already has three ways to let a key spend from funds it does not
own: SPL Token delegates, Squads v4 spending limits and Swig. Each is
described below from its source code, read at the commit named under
[Sources](#sources). What could not be checked in the source is marked
not verified.

### SPL Token delegate

`Approve` sets one `delegate` and one `delegated_amount` on one token
account, signed by the token account's owner. A second `Approve`
replaces the first delegate. A transfer signed by the delegate fails if
the amount exceeds `delegated_amount`, lowers it otherwise, and clears
the delegate when it reaches 0. `Revoke` clears the delegate of one
token account.

The `Account` struct has no expiry, no per call cap and no recipient
field, and the transfer checks none. A delegate covers tokens in a token
account. Native SOL in a system account is not covered; wrapped SOL in a
native mint token account is. A vault owned by a PDA can only approve a
delegate through a program that signs for it.

### Squads v4 spending limits

A `SpendingLimit` account belongs to one multisig and one vault index.
It holds a `mint` (`Pubkey::default()` for SOL), an `amount`, a `period`
(`OneTime`, `Day`, `Week` or `Month`, a month being 30 days), a
`remaining_amount`, `last_reset`, a `members` list of keys that may use
it, and a `destinations` list (empty means any address). A multisig can
hold many spending limits, each at its own address.

`spending_limit_use` checks the signer is in `members`, the mint matches
and the destination is listed. It resets `remaining_amount` to `amount`
once the period has passed, except for `OneTime`, then lowers it by the
amount or fails. For tokens the destination checked is the authority of
the destination token account. Tokens go through the token interface,
so Token-2022 is accepted. The account has no expiry field and no per
call cap. A spending limit only transfers.

A spending limit is added and removed by a config transaction
(`AddSpendingLimit`, `RemoveSpendingLimit`), executed once its proposal
is approved and its time lock has passed. A controlled multisig's
`config_authority` adds and removes them directly instead. One config
transaction can hold several actions, so several named limits can be
removed in one execution. The members of a spending limit are not tied
to the multisig's members; changing them means removing and adding the
limit again.

The repository lists audits by OtterSec, Neodyme, Certora (with formal
verification) and Trail of Bits, and names commit `64af733` as the fully
audited one, older than the commit read here. How widely it is used is
not verified.

### Swig

A Swig wallet holds roles. Each role has one authority and a list of
actions. Authorities are Ed25519, Secp256k1 and Secp256r1 (passkeys),
each with a session variant, and program execution authorities. A
session authority carries a session key that fails after
`current_session_expiration`, a slot, bounded by `max_session_length`.

The actions include `SolLimit` and `TokenLimit` (a remaining amount),
`SolRecurringLimit` and `TokenRecurringLimit` (an amount that resets
after a window in slots), `SolDestinationLimit` and
`TokenDestinationLimit` (a remaining amount to one destination, a token
account for tokens), recurring destination limits, stake limits, and
`Program`, `ProgramScope`, `ProgramCurated` and `ProgramAll`, which let
a role call other programs. No action is a per call cap.
`RemoveAuthorityV1` removes one role. No instruction removes every role
at once short of `CloseSwigV1`, which closes the wallet.

The repository lists an Accretion audit (2025) and a Halborn assessment
executive summary (August 2026).

## Considered Options

1. SPL Token delegates on the vault's token accounts.
2. A Squads v4 multisig with a spending limit per agent.
3. A Swig wallet with a role per agent.
4. A custom program with the grant semantics in its own instructions.

| Bound | SPL Token delegate | Squads v4 spending limit | Swig | This program |
| --- | --- | --- | --- | --- |
| Per call cap | No | No | No | Yes |
| Total cap | Yes, `delegated_amount` | Yes, `amount` per period | Yes, limit actions | Yes, `remaining` |
| Expiry | No | No | Session keys only, in slots | Yes, unix timestamp |
| Recipient list | No | Yes, empty means any | Yes, one destination limit each | Yes, empty means any |
| SOL | Wrapped SOL only | Yes | Yes | Yes |
| Multiple agents per vault | One delegate per token account | Yes | Yes | Yes |
| Revoke all in one instruction | No | Only by naming each limit in one config transaction | No | Yes, `revoke_all_grants` |
| Periodic reset | No | Yes, day, week or month | Yes, window in slots | No |
| Contract calls | No | No | Yes, program actions | No |
| Token-2022 | Not verified | Yes | Yes | No |
| Audit | Not verified | Yes, four firms | Yes, two firms | No |

The alternatives are stronger in these ways. Squads and Swig are
audited, and this program is not. Squads and Swig reset caps by period,
and Swig supports passkeys and scoped contract calls. Squads and Swig
accept Token-2022.

## Decision

Option 4.

- It keeps the account model of the Cardano custody contract: devices
  with full authority, grants per agent and asset, a generation that
  kills every grant. The Midnight custody contract is meant to share
  this model, so that one design spans the chains.
- It adds a per call cap, which none of the other options has, and
  revokes every grant in one instruction without naming them.
- Its surface is nine instructions, small enough to review in full.

## Consequences

- The program is unaudited, unlike Squads and Swig; see
  [known limitations](../security.md#known-limitations).
- Any one device acts alone. There is no quorum, unlike the threshold
  of a Squads multisig.
- There is no periodic reset. A device issues a new grant to renew a
  budget.
- There are no contract calls in v1. An agent can only transfer.
- A deployment that prefers an audited program for the same need should
  use Squads spending limits or Swig, and accept their bounds above.

## Sources

SPL Token, [solana-program/token](https://github.com/solana-program/token)
at `4b648c592f08d080c42dacad765ce6f8e39c8bee`:

- `interface/src/state.rs`: the `Account` struct, its `delegate`,
  `delegated_amount` and `is_native` fields.
- `interface/src/instruction.rs`: `Approve` and `Revoke`.
- `program/src/processor.rs`: `process_approve`, `process_revoke` and
  the delegate branch of `process_transfer`.

Squads v4, [Squads-Protocol/v4](https://github.com/Squads-Protocol/v4)
at `3a39735d0c56249bf2ce4b16b3229d7be87ad55f`:

- `programs/squads_multisig_program/src/state/spending_limit.rs`: the
  `SpendingLimit` account and `Period`.
- `programs/squads_multisig_program/src/instructions/spending_limit_use.rs`:
  the checks, the reset and the transfer.
- `programs/squads_multisig_program/src/instructions/multisig_add_spending_limit.rs`
  and `multisig_remove_spending_limit.rs`: the `config_authority` path.
- `programs/squads_multisig_program/src/state/config_transaction.rs` and
  `instructions/config_transaction_execute.rs`: the config actions,
  including `ChangeThreshold`, the approval and time lock checks.
- `README.md`: the audit list.

Swig, [anagrambuild/swig-wallet](https://github.com/anagrambuild/swig-wallet)
at `c64127837995818ef5d1e161bbc367391a1b5765`:

- `state/src/action/mod.rs`: the `Permission` enum.
- `state/src/action/sol_limit.rs`, `token_limit.rs`,
  `sol_recurring_limit.rs`, `sol_destination_limit.rs`,
  `token_destination_limit.rs`, `program.rs`, `program_all.rs` and
  `program_scope.rs`: the limit and program actions.
- `state/src/authority/mod.rs` and `ed25519.rs`: `AuthorityType` and the
  session expiry check.
- `state/src/swig.rs` and `state/src/role.rs`: the wallet header and its
  roles.
- `program/src/instruction.rs`, `program/src/actions/remove_authority_v1.rs`
  and `close_swig_v1.rs`: removing a role and closing the wallet.
- `program/src/actions/sign_v2.rs` and `program/src/util/token_integrity.rs`:
  SPL Token and Token-2022 accounts.
- `README.md`: the audit list.
