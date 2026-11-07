# Design

The program is one Anchor program with fourteen instructions. It stores
two kinds of account and signs for two more, the vault and the grant
vaults. This document describes them, the checks each instruction makes,
and how the design maps to the Cardano contract. Terms are defined in
the [overview](overview.md).
Why a custom program rather than an existing one is recorded in
[ADR 0001](adr/0001-a-custom-program-rather-than-existing-ones.md), and
why calls are signed by grant vaults in
[ADR 0002](adr/0002-contract-calls-through-grant-vaults.md).

## Accounts

| Account | Kind | Holds |
| --- | --- | --- |
| `CustodyAccount` | Program owned, Anchor account | `owner`, `devices`, `threshold`, `generation`, `next_grant_id`, its bump and the vault bump |
| Vault | System account with no data | The SOL. It is the authority of the vault's associated token accounts |
| `Grant` | Program owned, Anchor account | `account`, `id`, `grantee`, `generation`, `mint`, `per_call_cap`, `cap`, `remaining`, `period`, `last_reset`, `expires_at`, `recipients`, `programs`, its bump |
| Vault token account | Associated token account of SPL Token or Token-2022 | The tokens of one mint |
| Grant vault | System account with no data, one per grant id | What a call grant can use. It signs the grant's calls and is the authority of its own token accounts |
| Grant vault token account | Token account owned by the grant vault | Tokens of one mint, funded by devices, received in calls or sent by anyone |

The structs are in [state.rs](../programs/account_custody/src/state.rs).
A `mint` of `None` marks a SOL grant. The vault token accounts are not
created by the program. Anyone can create one with the associated token
account program and deposit to it.

The `CustodyAccount` is never closed. A `Grant` is closed by
`close_grant`. The vault holds no data and is never closed. A grant
vault holds no data and outlives its grant. `sweep_grant_vault` closes
its token accounts one mint at a time.

## Seeds

Every program address is a PDA of the program. The seed prefixes are in
[constants.rs](../programs/account_custody/src/constants.rs).

| Address | Seeds |
| --- | --- |
| `CustodyAccount` | `"account"`, owner key |
| Vault | `"vault"`, `CustodyAccount` key |
| `Grant` | `"grant"`, `CustodyAccount` key, grant id as a little endian `u64` |
| Vault token account | Associated token account of the vault for the mint and its token program |
| Grant vault | `"grant_vault"`, `CustodyAccount` key, grant id as a little endian `u64` |

The owner key fixes the account address, so one key creates at most one
account. The account address fixes the vault, so the vault never moves
while devices change. Both bumps are stored at creation and reused.

`next_grant_id` starts at 0 and rises by one at every issue. A grant is
created only at the address of the account's current `next_grant_id`,
so ids are never reused, even after a grant is closed.

A grant vault is derived from the account and the grant id, not from
the grant's address, so a device can reach it after the grant is
closed. Its bump is not stored. Each instruction that names it derives
the canonical bump.

## Instructions

After creation, every instruction checks the `CustodyAccount` against
its seeds and stored bump. Every instruction that names the vault
checks it against the account's vault seeds and stored vault bump.
"Threshold" in the table means the approvals described in
[Approvals](#approvals).

| Instruction | Signers | Checks | Effect |
| --- | --- | --- | --- |
| `create_account` | Owner, payer | 1 to 8 distinct devices; the owner is among them; a threshold of 1 to the number of devices, at most 3; no account yet at the owner's address | Creates the account with the threshold at generation 0 and grant id 0 |
| `set_devices` | Device, approving devices | Signer is a device; threshold; 1 to 8 distinct devices; a threshold of 1 to the number of new devices, at most 3 | Replaces the device list and the threshold |
| `withdraw_sol` | Device, approving devices | Signer is a device; threshold | Transfers lamports from the vault to any address |
| `withdraw_token` | Device, approving devices | Signer is a device; threshold; the token program is SPL Token or Token-2022; source is the vault's associated token account for the mint and token program; destination has the same mint | Transfers tokens to the destination |
| `issue_grant` | Device, approving devices, payer | Signer is a device; threshold; grant address derives from `next_grant_id`; both caps greater than zero; the per call cap must not exceed the cap; period 0 or at least 60 seconds; expiry in the future; at most 8 distinct recipients; at most 4 distinct programs; programs only on a token grant; no forbidden program | Creates the grant under the current generation with `remaining` equal to `cap` and `last_reset` set to now, and raises `next_grant_id` |
| `renew_grant` | Device, approving devices | Signer is a device; threshold; the grant's `account` is this account; the grant's generation equals the account's (`GrantDead`); the new program list is empty exactly when the grant's is (`GrantKindChanged`); the issue rules on the new terms | Replaces `per_call_cap`, `cap`, `period`, `expires_at`, `recipients` and `programs`, sets `remaining` to the new cap and `last_reset` to now |
| `close_grant` | Device | Signer is a device; the grant's `account` is this account | Deletes the grant and moves its rent to the vault |
| `revoke_all_grants` | Device | Signer is a device | Raises `generation` by one |
| `spend_sol` | Grantee | The grant's `account` is this account; signer is the grantee; the grant is a transfer grant; the grant is for SOL; destination is a system account; the spend rules | Refills the grant when a period has passed, lowers `remaining` and transfers lamports to the destination |
| `spend_token` | Grantee | The grant's `account` is this account; signer is the grantee; the grant is a transfer grant; the grant is for this mint; the token program is SPL Token or Token-2022; source is the vault's associated token account for the mint and token program; destination has the same mint; the spend rules | Refills the grant when a period has passed, lowers `remaining` and transfers tokens to the destination |
| `call_with_grant` | Grantee | See [Calls](#calls) | Refills the grant when a period has passed, calls the target with the grant vault as signer and lowers `remaining` by the net outflow of the grant's mint |
| `fund_grant` | Device, approving devices, payer | Signer is a device; threshold; the grant's `account` is this account; the grant is a call grant (`NotCallGrant`); the grant is for this mint; the token program is SPL Token or Token-2022; source is the vault's associated token account for the mint and token program; destination is the grant vault's associated token account for the mint and token program, created by the payer if missing | Transfers tokens from the vault to the grant vault |
| `sweep_grant_vault` | Device | Signer is a device; the grant vault derives from this account and the given grant id; the token program is SPL Token or Token-2022; source is a token account of the mint and token program owned by the grant vault; destination is the vault's associated token account for the mint and token program | Transfers the source's whole balance to the destination, closes the source with its rent to the vault, and transfers every lamport of the grant vault to the vault |
| `device_call` | Device, approving devices | Signer is a device; threshold; the grant vault derives from this account and the given grant id; the target is executable | Calls the target with the grant vault as signer. No cap applies |

`close_grant`, `revoke_all_grants` and `sweep_grant_vault` need one
device whatever the threshold, so stopping agents and returning a grant
vault's funds to the vault never wait for a quorum.

`issue_grant` and `renew_grant` check the new terms with the same rules,
`Grant::check_terms`, in this order: both caps greater than zero and the
per call cap at most the cap (`InvalidCap`), a period of 0 or at least
`MIN_PERIOD`, 60 seconds (`InvalidPeriod`), expiry in the future
(`InvalidExpiry`), at most `MAX_RECIPIENTS` recipients
(`TooManyRecipients`), no duplicate recipient (`DuplicateRecipient`),
at most `MAX_PROGRAMS` programs (`TooManyPrograms`), no duplicate
program (`DuplicateProgram`), a non empty program list only on a token
grant (`CallsNeedTokenGrant`), and no program in `FORBIDDEN_PROGRAMS`
(`ForbiddenProgram`). The constants are in
[constants.rs](../programs/account_custody/src/constants.rs).

`renew_grant` accepts an expired grant but not a dead one. It never
changes the grant's `account`, `id`, `grantee`, `generation`, `mint` or
bump, so the grant keeps its address and its grant vault. It refuses new
terms that would turn a transfer grant into a call grant or the reverse
(`GrantKindChanged`), checked before the issue rules. The new cap
replaces `remaining` whatever was spent before, and a new period starts
at the renewal: `last_reset` is set to the current unix timestamp.

A grant with a non empty `programs` list is a call grant. `spend_sol`
and `spend_token` refuse it (`CallGrantCannotTransfer`), so its agent
can only call. A grant with no programs is a transfer grant and cannot
call.

The spend rules live in `Grant::spend` and run in this order:

1. The grant's generation equals the account's (`GrantDead`).
2. The current unix timestamp is at or before `expires_at`
   (`GrantExpired`).
3. The grant refills, as described in [Periodic reset](#periodic-reset).
4. The amount is greater than zero (`ZeroAmount`).
5. The amount is at most `per_call_cap` (`PerCallCapExceeded`).
6. The recipient list is empty or holds the recipient
   (`RecipientNotAllowed`).
7. The amount is at most `remaining`, which it then lowers
   (`CapExceeded`).

The error names are those of `CustodyError` in
[errors.rs](../programs/account_custody/src/errors.rs). Counters use
checked arithmetic and fail with `Overflow`.

Outside `call_with_grant` and `device_call`, the only programs the
program calls are the system program, to create accounts and transfer
SOL, the mint's token program, SPL Token or Token-2022, for
`transfer_checked` and `close_account`, and the associated token account
program, to create a grant vault token account. Anchor checks every one
of these program ids. A Token-2022 mint's transfer hook program is
called by Token-2022, not by this program; see
[Token programs](#token-programs). The vault signs only transfers. A
grant vault signs only `sweep_grant_vault` transfers and closes, and the
calls.

## Approvals

`set_devices`, `withdraw_sol`, `withdraw_token`, `issue_grant`,
`renew_grant`, `fund_grant` and `device_call` take three device
accounts: the `device` signer, then two optional signers,
`second_device` and `third_device`. A client leaves an optional signer
out by passing the program id in its place, Anchor's encoding of an
absent optional account. The checks are, in this order:

1. The `device` signer is a device of the account (`NotDevice`).
2. `CustodyAccount::approvals` counts the devices of the account found
   among the three signers. Each device counts once, so a key passed in
   two slots counts once, and a signer that is not a device counts for
   nothing.
3. The count is at least the account's `threshold`
   (`NotEnoughApprovals`).

Approvals never come from the remaining accounts. `withdraw_token` and
`fund_grant` forward them to a transfer hook and `device_call` to the
called program, so an account there carries no authority over the
custody account. With three device slots, an instruction counts at most
three approvals, so `threshold` is 1 to the number of devices and at
most `MAX_THRESHOLD`, 3. `create_account` and `set_devices` refuse any
other value (`InvalidThreshold`). `set_devices` is approved under the
current devices and threshold and sets the new ones.

## Calls

`call_with_grant` and `device_call` forward their remaining accounts, in
order and with their signer and writable flags, to the target program,
mark the grant vault as a signer, and invoke the target with the grant
vault seeds. Neither ever signs with the vault, so a call reaches only
what the grant vault holds. A position a call opens in another program
belongs to that grant vault, and no other grant can sign for it.

`device_call` checks only the device approvals, as listed in
[Approvals](#approvals), and that the target is executable. It applies
no cap, so the devices can unwind what an agent opened.

`call_with_grant` checks, in this order:

1. The grant's `account` is this account (Anchor's `ConstraintHasOne`)
   and the signer is its grantee (`NotGrantee`).
2. The grant vault derives from this account and the grant's id.
3. The target is executable and listed in the grant's `programs`
   (`ProgramNotAllowed`). An empty list, a transfer grant, allows no
   call.
4. The grant's generation equals the account's (`GrantDead`).
5. The current unix timestamp is at or before `expires_at`
   (`GrantExpired`).
6. The grant refills, as described in [Periodic reset](#periodic-reset).

Before the call it records a snapshot of:

- the grant vault's lamports;
- every remaining account owned by SPL Token or Token-2022 that parses
  as a token account whose token owner is the grant vault: its address,
  token program, mint, amount, delegate, delegated amount, close
  authority and lamports. For a native SOL account the lamports recorded
  are its lamports minus its amount. An address listed more than once is
  recorded once.

After the call it verifies the grant vault, then each recorded token
account in turn, in this order:

1. The grant vault is still owned by the system program and holds no
   data (`VaultChanged`).
2. The grant vault holds at least as many lamports as before
   (`UnexpectedOutflow`).
3. Each recorded token account still parses as a token account of the
   grant vault under the same token program, with the same mint,
   delegate and close authority, and a delegated amount no larger than
   before (`VaultChanged`). A closed or reassigned account fails this
   check.
4. Each recorded token account holds at least as many lamports as
   before, counted as above (`UnexpectedOutflow`).
5. Each recorded token account of a mint other than the grant's holds at
   least as many tokens as before (`UnexpectedOutflow`).

The net outflow is the recorded total of the grant's mint minus its
total after the call, or zero when the total did not fall. Tokens that
come in offset tokens that go out within the same call, but never raise
`remaining`. A call with no net outflow is allowed and changes nothing.
A net outflow above zero must be at most `per_call_cap`
(`PerCallCapExceeded`) and at most `remaining` (`CapExceeded`), and
lowers `remaining`. Recipients do not apply to calls. Any failure
reverts the whole call.

The target cannot call back into this program: the runtime refuses
reentry into a program already on the call stack.

## Periodic reset

A grant stores `cap`, the amount `remaining` is set to, `period`, in
seconds, and `last_reset`, the unix timestamp at which the current
period started. `issue_grant` and `renew_grant` set `remaining` to
`cap` and `last_reset` to the current unix timestamp. A period of 0
means the grant never refills, so `cap` is a lifetime cap until a
renewal.

`Grant::refill` runs in `Grant::spend` and in `call_with_grant`, after
the grant is found live and unexpired and before any cap is checked.
With `now` the current unix timestamp, when `period` is above zero and
`now - last_reset` is at least `period`:

- `remaining` is set to `cap`;
- `last_reset` advances by `period * ((now - last_reset) / period)`,
  the whole periods passed.

So periods stay aligned to the issue or renewal time, and periods that
pass with no spend are skipped rather than added up: unused cap never
carries over. Within one period, from `last_reset` to
`last_reset + period`, the grantee can move at most `cap`. The refill
is written only when the instruction succeeds, so a refused spend or
call leaves the grant unchanged. The subtraction, multiplication and
addition are checked (`Overflow`).

## Grant vaults

A device moves tokens of the grant's mint into the grant vault with
`fund_grant`. A call grant's agent works only with what is there.
`sweep_grant_vault` takes a grant id, not a grant, so it works on a live,
dead or closed grant's grant vault. It moves one mint at a time and
closes that token account, and moves any lamports of the grant vault to
the vault. `fund_grant` and `sweep_grant_vault` handle SPL Token and
Token-2022. `sweep_grant_vault` needs a grant vault token account to
close, and needs the vault's associated token account for the mint to
exist; it does not create it. Anything else a grant vault holds, such
as lamports when it has no token account left or a position in another
program, the threshold of devices moves with `device_call`.

Anyone can send tokens or lamports to a grant vault. Tokens of the
grant's mint sent there can be used by its agent as if the devices had
funded them.

## Token programs

`withdraw_token`, `spend_token`, `fund_grant` and `sweep_grant_vault`
take the token program as an interface account that must be SPL Token
or Token-2022, and the mint and token accounts as accounts of either
program. The vault token account is the associated token account of the
vault for the mint under that token program. Every transfer is a
`transfer_checked` with the mint's decimals, the helper in
[vault.rs](../programs/account_custody/src/vault.rs).

A Token-2022 mint with a transfer fee withholds the fee from what the
destination receives. The amount passed to `transfer_checked` is what
leaves the vault or grant vault, and that amount counts against the
caps: a spend of 100 tokens of a mint with a 1% fee lowers `remaining`
by 100 and pays the recipient 99. A call measures the net outflow from
the grant vault token accounts, so a fee paid in a call counts the same
way. The fee withheld in a grant vault token account after `fund_grant`
blocks its close: `sweep_grant_vault` fails with Token-2022's
`AccountHasWithheldTransferFees` until anyone moves the withheld fees to
the mint with Token-2022 `HarvestWithheldTokensToMint`, which needs no
signer.

A Token-2022 mint with a transfer hook names a hook program that
Token-2022 calls on every transfer, with the extra accounts listed in
the hook's validation account for the mint. The caller passes the hook
program, the validation account and those extra accounts as the
remaining accounts of the instruction. The program reads the hook
program from the mint and, with the transfer hook interface's
`add_extra_accounts_for_execute_cpi`, adds the accounts the validation
account lists, the validation account and the hook program to its
`transfer_checked`. Token-2022 then calls the hook. The hook receives
the vault or grant vault as a read only non signer, and every extra
account as a non signer, so it never holds their signature. A hook that
fails, or a missing hook account, makes the whole instruction fail and
changes nothing, the grant's `remaining` included. A mint without a hook
ignores the remaining accounts.

`call_with_grant` already reads grant vault token accounts of both token
programs, with their extensions, as listed in [Calls](#calls).

What the program cannot remove: a Token-2022 mint's permanent delegate
can move the vault's and grant vaults' tokens, and a mint's freeze
authority can freeze their token accounts, whatever the grants say.
Confidential transfers are not supported; the program only moves public
balances.

## Grant validation

A `Grant` is passed as `Account<Grant>` with `has_one = account`.
Anchor checks its owner and discriminator. It is not checked against
its seeds on a spend, a call, a fund, a renewal or a close.
[Security](security.md#grant-and-account-substitution) explains why
this is sufficient.

## Relation to the Cardano contract

The Cardano contract is three Plutus validators: a permanent proxy that
holds every account's funds, a replaceable logic that holds the rules,
and a per owner stake script that gives each account its own address.
On Solana the split is not needed.

| Cardano | Solana |
| --- | --- |
| Account script address | Vault PDA |
| Proxy, holding funds and pinning the control UTxO | The program, signing for the vault |
| Logic, `logic_v1` | The program's instructions |
| Stake script, deriving the address from the owner | `CustodyAccount` seeds from the owner key |
| Single registration of the stake credential | `init` of the `CustodyAccount`, which fails if it exists |
| Control UTxO and account state | `CustodyAccount` |
| Grant UTxO and grant token | `Grant` |
| Generation that kills older grants | `generation`, raised by `revoke_all_grants` |
| Revoke and sweep a grant | `close_grant` |
| Fee sponsor | Payer |

What is dropped, and why:

- **Logic upgrades.** On Cardano each account names its logic and a
  device can move it to another version. On Solana a program upgrade is
  program wide, decided by the upgrade authority, not per account.
- **The proxy and its token rules.** On Cardano anyone can send a UTxO
  with any datum to the account address, so the proxy authenticates the
  state and grants by tokens. Here the program owns its accounts, and
  Anchor checks the owner and discriminator, so no tokens are needed.
  The vault PDA replaces the script address. Only the program can sign
  for it, and only through the instructions above.
- **The stake script.** It gives each Cardano account its own address
  and reward account. Here the seeds give each owner its own address.
  Staking is out of scope.
- **Fee bound.** On Cardano a grant spend is paid from the account's
  funds, so the fee counts against the grant's caps. On Solana the
  transaction fee is paid by the fee payer, a signer of the transaction.
  The vault never pays a fee, so a grant needs no fee bound.
- **Reserves.** On Cardano they keep an owner transaction from losing an
  input to an agent spend of the same UTxO. A Solana transaction writes
  to accounts instead of consuming UTxOs, so none are needed.

The program leaves out confidential transfers, passkey (secp256r1)
devices and staking.
