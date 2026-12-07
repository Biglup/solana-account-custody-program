# Design

The program is one Anchor program with seventeen instructions. It stores
two kinds of account and signs for two more, the vault and the grant
vaults, and creates stake accounts that the stake program owns. This
document describes them, the checks each instruction makes, and how the
design maps to the Cardano contract. Terms are defined in the
[overview](overview.md).
Why a custom program rather than an existing one is recorded in
[ADR 0001](adr/0001-a-custom-program-rather-than-existing-ones.md), and
why calls are signed by grant vaults in
[ADR 0002](adr/0002-contract-calls-through-grant-vaults.md).

## Accounts

| Account | Kind | Holds |
| --- | --- | --- |
| `CustodyAccount` | Program owned, Anchor account | `owner`, `devices`, `threshold`, `generation`, `next_grant_id`, `nonce`, its bump and the vault bump |
| Vault | System account with no data | The SOL. It is the authority of the vault's associated token accounts |
| `Grant` | Program owned, Anchor account | `account`, `id`, `grantee`, `generation`, `mint`, `per_call_cap`, `cap`, `remaining`, `period`, `last_reset`, `expires_at`, `recipients`, `programs`, its bump |
| Vault token account | Associated token account of SPL Token or Token-2022 | The tokens of one mint |
| Grant vault | System account with no data, one per grant id | What a call grant can use. It signs the grant's calls and is the authority of its own token accounts |
| Grant vault token account | Token account owned by the grant vault | Tokens of one mint, funded by devices, received in calls or sent by anyone |
| Stake account | Owned by the stake program, one per stake index | SOL from the vault, delegated to a vote account, with the vault as staker and withdrawer |

The structs are in [state.rs](../programs/account_custody/src/state.rs).
Each device is a `Device`: `Ed25519`, a Solana key that approves by
signing the transaction, or `Secp256r1`, a passkey stored as its 33 byte
compressed P-256 public key, which approves as described in
[Passkeys](#passkeys), its key's length being `PASSKEY_KEY_LEN`. Borsh
encodes a `Device` as its variant byte, 0 for `Ed25519` or 1 for
`Secp256r1`, followed by its 32 or 33 byte key, so the `devices`
argument of `create_account` and `set_devices` is a little endian `u32`
count followed by 33 or 34 bytes per device. `nonce`
counts the instructions approved by passkeys. A `mint` of `None` marks a
SOL grant. The vault token accounts are not created by the program.
Anyone can create one with the associated token account program and
deposit to it.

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
| Stake account | `"stake"`, `CustodyAccount` key, stake index as a little endian `u32` |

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
"Threshold" in the table means the account's threshold of approvals and
"one approval" a single one, both described in [Approvals](#approvals).
Every instruction that takes approvals also takes the instructions
sysvar, checked by address.

| Instruction | Signers | Checks | Effect |
| --- | --- | --- | --- |
| `create_account` | Owner, payer | 1 to 8 distinct devices; the owner is among them as an `Ed25519` device; a threshold of 1 to the approvals the devices can give; no account yet at the owner's address | Creates the account with the threshold at generation 0, grant id 0 and nonce 0 |
| `set_devices` | Approving devices | Threshold; 1 to 8 distinct devices; a threshold of 1 to the approvals the new devices can give | Replaces the device list and the threshold |
| `withdraw_sol` | Approving devices | Threshold | Transfers lamports from the vault to any address |
| `withdraw_token` | Approving devices | Threshold; the token program is SPL Token or Token-2022; source is the vault's associated token account for the mint and token program; destination has the same mint | Transfers tokens to the destination |
| `issue_grant` | Approving devices, payer | Threshold; grant address derives from `next_grant_id`; both caps greater than zero; the per call cap must not exceed the cap; period 0 or at least 60 seconds; expiry in the future; at most 4 distinct recipients; at most 4 distinct programs; programs only on a token grant; recipients only on a transfer grant; no forbidden program | Creates the grant under the current generation with `remaining` equal to `cap` and `last_reset` set to now, and raises `next_grant_id` |
| `renew_grant` | Approving devices | Threshold; the grant's `account` is this account; the grant's generation equals the account's (`GrantDead`); the new program list is empty exactly when the grant's is (`GrantKindChanged`); the issue rules on the new terms | Replaces `per_call_cap`, `cap`, `period`, `expires_at`, `recipients` and `programs`, sets `remaining` to the new cap and `last_reset` to now |
| `close_grant` | Approving device | One approval; the grant's `account` is this account | Deletes the grant and moves its rent to the vault |
| `revoke_all_grants` | Approving device | One approval | Raises `generation` by one |
| `spend_sol` | Grantee | The grant's `account` is this account; signer is the grantee; the grant is a transfer grant; the grant is for SOL; destination is a system account; the spend rules | Refills the grant when a period has passed, lowers `remaining` and transfers lamports to the destination |
| `spend_token` | Grantee | The grant's `account` is this account; signer is the grantee; the grant is a transfer grant; the grant is for this mint; the token program is SPL Token or Token-2022; source is the vault's associated token account for the mint and token program; destination has the same mint; the spend rules | Refills the grant when a period has passed, lowers `remaining` and transfers tokens to the destination |
| `call_with_grant` | Grantee | See [Calls](#calls) | Refills the grant when a period has passed, calls the target with the grant vault as signer and lowers `remaining` by the net outflow of the grant's mint |
| `fund_grant` | Approving devices, payer | Threshold; the grant's `account` is this account; the grant is a call grant (`NotCallGrant`); the grant is for this mint; the token program is SPL Token or Token-2022; source is the vault's associated token account for the mint and token program; destination is the grant vault's associated token account for the mint and token program, created by the payer if missing | Transfers tokens from the vault to the grant vault |
| `sweep_grant_vault` | Approving device | One approval; the grant vault derives from this account and the given grant id; the token program is SPL Token or Token-2022; source is a token account of the mint and token program owned by the grant vault; destination is the vault's associated token account for the mint and token program | Transfers the source's whole balance to the destination, closes the source with its rent to the vault, and transfers every lamport of the grant vault to the vault |
| `device_call` | Approving devices | Threshold; the grant vault derives from this account and the given grant id; the target is executable and not this program (`CallToSelf`) | Calls the target with the grant vault as signer. No cap applies |
| `stake_sol` | Approving devices | Threshold; the stake account derives from this account and the given index; the rent, clock, stake history and stake config accounts by address; the stake and system programs | Creates the stake account, the vault paying what the address lacks of the amount plus its rent exempt reserve, initializes it with the vault as staker and withdrawer and no lockup, and delegates it to the vote account. See [Staking](#staking) |
| `deactivate_stake` | Approving devices | Threshold; the stake account derives from this account and the given index and is owned by the stake program; the clock by address; the stake program | Deactivates the stake account, signed by the vault as staker |
| `withdraw_stake` | Approving devices | Threshold; the stake account derives from this account and the given index and is owned by the stake program; the clock and stake history by address; the stake program | Withdraws the amount from the stake account to the vault, signed by the vault as withdrawer |

`close_grant`, `revoke_all_grants` and `sweep_grant_vault` need one
approval whatever the threshold, so stopping agents and returning a grant
vault's funds to the vault never wait for a quorum.

`issue_grant` and `renew_grant` check the new terms with the same rules,
`Grant::check_terms`, in this order: both caps greater than zero and the
per call cap at most the cap (`InvalidCap`), a period of 0 or at least
`MIN_PERIOD`, 60 seconds (`InvalidPeriod`), expiry in the future
(`InvalidExpiry`), at most `MAX_RECIPIENTS` recipients
(`TooManyRecipients`), no duplicate recipient (`DuplicateRecipient`),
at most `MAX_PROGRAMS` programs (`TooManyPrograms`), no duplicate
program (`DuplicateProgram`), a non empty program list only on a token
grant (`CallsNeedTokenGrant`), no recipient on a grant that lists
programs (`RecipientsNeedTransferGrant`), and no program in
`FORBIDDEN_PROGRAMS` (`ForbiddenProgram`). The constants are in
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
`transfer_checked` and `close_account`, the associated token account
program, to create a grant vault token account, and the stake program,
to initialize, delegate, deactivate and withdraw a stake account. Anchor
checks every one of these program ids. A Token-2022 mint's transfer hook
program is called by Token-2022, not by this program; see
[Token programs](#token-programs). The vault signs only transfers, the
creation of a stake account, and the stake program's delegate,
deactivate and withdraw of its own stake accounts. A grant vault signs
only `sweep_grant_vault` transfers and closes, and the calls.

## Approvals

Every instruction that acts for the devices takes up to three device
signers and a final `passkeys` argument. `set_devices`, `withdraw_sol`,
`withdraw_token`, `issue_grant`, `renew_grant`, `fund_grant`,
`device_call`, `stake_sol`, `deactivate_stake` and `withdraw_stake` take
three optional signers, `device`, `second_device` and
`third_device`. `close_grant`, `revoke_all_grants` and
`sweep_grant_vault` take one, `device`. A client leaves an optional
signer out by passing the program id in its place, Anchor's encoding of
an absent optional account. `passkeys` is a list of `PasskeyApproval`,
empty when no passkey approves. `approval::approve` makes the checks,
first in each instruction handler, in this order:

1. When `passkeys` is not empty, each approval passes the checks of
   [Passkeys](#passkeys), and the key its secp256r1 instruction verifies
   is a `Secp256r1` device of the account (`NotDevice`). The account's
   `nonce` then rises by one.
2. `CustodyAccount::approvals` counts the `Ed25519` devices of the
   account found among the signers and the `Secp256r1` devices found
   among the passkey keys. Each device counts once, so a key passed in
   two slots or two approvals counts once, and a signer that is not a
   device counts for nothing.
3. The count is above zero (`NotDevice`).
4. The count is at least the account's `threshold` for an instruction
   that needs the threshold, or at least 1 for the others
   (`NotEnoughApprovals`).

Approvals never come from the remaining accounts. `withdraw_token`,
`fund_grant` and `sweep_grant_vault` forward them to a transfer hook and
`device_call` to the called program, so an account there carries no
authority over the custody account.

An instruction counts at most `MAX_SIGNERS`, 3, `Ed25519` approvals, one
per slot, and carries at most `MAX_PASSKEYS`, 1, passkey approval
(`TooManyPasskeys`), checked before any other. `create_account` and
`set_devices` refuse a threshold of 0, above what the devices can give,
one `Secp256r1` device plus up to 3 `Ed25519` devices, or above
`MAX_THRESHOLD`, 3 (`InvalidThreshold`), so the devices can reach the
threshold within one transaction. With the largest arguments that
transaction may need to be a version 0 transaction with a lookup table
and to leave out optional parts, as [Transaction
size](#transaction-size) shows. An account whose devices are all
passkeys has a threshold of 1: any one of its passkeys acts alone. A
quorum of 2 or 3 combines one passkey with `Ed25519` devices.
`set_devices` is approved under the current devices and threshold and
sets the new ones.

## Passkeys

A passkey device approves an instruction with a WebAuthn assertion, as
produced by `navigator.credentials.get` in a browser or the platform
passkey API on a phone, and the Solana secp256r1 signature verification
precompile checks the assertion's signature. The fee payer can be any
funded key, so a user with passkey devices only needs no Solana key of
its own.
The verification is in
[passkey.rs](../programs/account_custody/src/passkey.rs).

Passkey approvals need a cluster where the secp256r1 precompile is
active. The program only reads the secp256r1 instruction; the runtime
verifies its signature. Where the precompile is not active, a
transaction holding a secp256r1 instruction fails, so an account whose
devices are all passkeys cannot act there.

### Challenge

The challenge the passkey signs binds the approval to this program, the
account, the account's current `nonce`, the approval's `valid_until`,
the instruction and its accounts with their signer and writable flags.
It does not bind the cluster, since the program cannot read the genesis
hash; see [Security](security.md#known-limitations).
With `||` for concatenation and
`sha256` for SHA-256, it is:

```text
digest = sha256(
    "solana-account-custody"               22 bytes, PASSKEY_DOMAIN
    || program id                          32 bytes
    || CustodyAccount key                  32 bytes
    || nonce                               8 bytes, little endian u64
    || valid_until                         8 bytes, little endian i64
    || sha256(accounts)                    32 bytes
    || sha256(instruction data prefix)     32 bytes
)
challenge = base64url(digest), without padding, 43 characters
```

- `nonce` is the `CustodyAccount`'s `nonce` when the instruction runs.
- `valid_until` is the unix timestamp the approval carries.
- `accounts` is, for every account of the instruction in order, the
  remaining accounts included, its 32 byte key followed by one flags
  byte: bit 0, `0x01`, set when the account is a signer and bit 1,
  `0x02`, set when it is writable. An absent optional signer counts as
  the program id in its slot, with no flags.
- The flags are the ones the instructions sysvar shows, which are the
  transaction's, not the instruction's: an account is a signer when the
  transaction requires its signature, and writable when the transaction
  locks it as writable, that is when any of its instructions marks it
  writable or it is the fee payer, unless the runtime demotes it as a
  reserved account, such as a sysvar or a builtin program, or as a
  program the transaction invokes. A device signer that also pays the
  fee is therefore a writable signer. A client computes the flags from
  the transaction it will send.
- The instructions sysvar shows the same keys and flags for a version 0
  transaction that loads accounts from address lookup tables as for a
  legacy transaction, so the challenge does not depend on the
  transaction's format. Test:
  `instructions_sysvar_resolves_lookup_table_accounts` in
  [passkeys.rs](../programs/account_custody/tests/passkeys.rs).
- `instruction data prefix` is the instruction data, the 8 byte Anchor
  discriminator and every argument, without the borsh encoded `passkeys`
  argument at its end. A client builds the instruction with an empty
  `passkeys` list, whose encoding is the four zero bytes of its length,
  and drops those four bytes.

Test vector, checked by `challenge_matches_test_vector` in
[passkey.rs](../programs/account_custody/src/passkey.rs):

| Input | Value |
| --- | --- |
| Program id | `CcG6jJHBxDhy2VmHBCyM2LQVobA4vCUNyaZbefLZEXdH` |
| `CustodyAccount` key | 32 bytes of `0x03` |
| `nonce` | 5 |
| `valid_until` | 1700000000 |
| Accounts | 32 bytes of `0x01` with flags `0x03`, then 32 bytes of `0x02` with flags `0x00` |
| Instruction data prefix | `07 08 09` |
| Challenge | `qEny_XD7573kxUwJDfWjQS52w0A-NxIvHD1D5SaXR28` |

### Client

A client approves an instruction with a passkey as follows:

1. Reads the cluster time, the `unix_timestamp` of the `Clock` sysvar
   or the `getBlockTime` of a recent slot, rather than the device's
   clock. Picks `valid_until`, at most `MAX_APPROVAL_AGE`, 600 seconds,
   ahead of the cluster time when the instruction will run, and
   computes the challenge.
2. Requests an assertion with the challenge's 32 byte digest as the
   WebAuthn challenge. The browser places its base64url encoding in the
   client data. Requesting user verification is recommended; see
   [Security](security.md#trust-assumptions).
3. Converts the assertion's signature, which WebAuthn encodes for ES256
   as an ASN.1 DER sequence of two integers, to the raw 64 bytes
   `r || s`, each a 32 byte big endian integer padded with leading
   zeros. The precompile needs `s` in the lower half of the curve order
   `n`, so a client then replaces a higher `s` with `n - s`.
4. Builds the message `authenticator_data || sha256(client_data_json)`,
   exactly the bytes the passkey signed, and a secp256r1 instruction,
   with no accounts, that verifies the signature of the message by the
   passkey's compressed public key:

   ```text
   offset  size  field
   0       1     number of signatures, 1
   1       1     padding, 0
   2       2     signature offset, 16
   4       2     signature instruction index
   6       2     public key offset, 80
   8       2     public key instruction index
   10      2     message offset, 113
   12      2     message size
   14      2     message instruction index
   16      64    signature, r || s
   80      33    compressed public key
   113     n     message
   ```

   The seven offsets are little endian `u16`. Each instruction index is
   `u16::MAX`, meaning the secp256r1 instruction itself, or its own index
   in the transaction. `u16::MAX` is preferred: the instruction then
   stays valid wherever it moves in the transaction, for example when a
   wallet adds compute budget instructions before it. Only the
   approval's `precompile_index` must then follow it, and the challenge
   does not cover the `passkeys` argument that holds it.
5. Replaces the empty `passkeys` argument with the borsh encoding of the
   approvals, a little endian `u32` count followed by each
   `PasskeyApproval`, whose fields are, in order:

   ```text
   client_data_json    Vec<u8>   little endian u32 length, then the
                                 client data bytes exactly as signed
   precompile_index    u8        index in the transaction of its
                                 secp256r1 instruction
   valid_until         i64       little endian unix timestamp
   ```

   The approval carries neither the public key nor the authenticator
   data: the program takes the key from the secp256r1 instruction, which
   identifies the approving device, and the authenticator data from its
   message, all but the last 32 bytes.

Two instructions approved by passkeys in one transaction on the same
account are approved at consecutive nonces: the first at the account's
nonce `n` and the second at `n + 1`, since the first raises it. Each has
its own secp256r1 instruction.

The TypeScript client in [clients/ts](../clients/ts) implements these
steps with `getPasskeyChallenge`, `getPasskeyApproval` and
`withPasskeyApprovals`. Its tests reproduce the test vector above and the
client vector below byte for byte, in
[vector.test.ts](../clients/ts/test/vector.test.ts).

### Client vector

`withdraw_sol_approval_matches_client_vector` in
[passkeys.rs](../programs/account_custody/tests/passkeys.rs) builds a
passkey approval of a real `withdraw_sol`, checks every value below and
sends it. The passkey alone approves, so all three device slots are
absent, and a relayer that is not in the instruction pays the fee.

| Input | Value |
| --- | --- |
| Program id | `CcG6jJHBxDhy2VmHBCyM2LQVobA4vCUNyaZbefLZEXdH` |
| Passkey key | `0245fad80a02a34e942bd7ee77715d42a6de633a916747f7f076e577a2109792e0` |
| `CustodyAccount` key | `HrBsT8Q4bub8jFBVccc4PLCCLDzKcBnUrc6Kw139WoRr` |
| `nonce` | 0 |
| Cluster time | 1700000000 |
| `valid_until` | 1700000120 |
| Action | Withdraw 10000000 lamports to `GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq`, 32 bytes of `0x04` |

The accounts, in order, with their flags:

| Account | Key | Flags |
| --- | --- | --- |
| `device` | `CcG6jJHBxDhy2VmHBCyM2LQVobA4vCUNyaZbefLZEXdH`, absent | `0x00` |
| `second_device` | `CcG6jJHBxDhy2VmHBCyM2LQVobA4vCUNyaZbefLZEXdH`, absent | `0x00` |
| `third_device` | `CcG6jJHBxDhy2VmHBCyM2LQVobA4vCUNyaZbefLZEXdH`, absent | `0x00` |
| `account` | `HrBsT8Q4bub8jFBVccc4PLCCLDzKcBnUrc6Kw139WoRr` | `0x02` |
| `vault` | `AwnL83MbKYfA23LHEXTfWoHLsZ1HJsMHr2Mcgwg4hbV7` | `0x02` |
| `destination` | `GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq` | `0x02` |
| `system_program` | `11111111111111111111111111111111` | `0x00` |
| `instructions_sysvar` | `Sysvar1nstructions1111111111111111111111111` | `0x00` |

The instruction data prefix is the discriminator `91834a8841892a26`,
the first 8 bytes of `sha256("global:withdraw_sol")`, then the amount
as a little endian `u64`, `8096980000000000`. The assertion's values:

| Value | Bytes |
| --- | --- |
| Challenge | `jYC4ulVuNrr67mr1lUuWwc3ssd0oCzJBwYN5QGnDT-c` |
| Authenticator data | `eca1ab56a47b16311220e4d86e60348b492f7cb46895290e176e70359742e41c0100000001`: the SHA-256 of the relying party id `wallet.example.com`, the user present flag and a signature counter of 1 |
| Client data | `{"type":"webauthn.get","challenge":"jYC4ulVuNrr67mr1lUuWwc3ssd0oCzJBwYN5QGnDT-c","origin":"https://wallet.example.com","crossOrigin":false}` |
| Signed message | `eca1ab56a47b16311220e4d86e60348b492f7cb46895290e176e70359742e41c01000000013175013a6aa4db95428fb8ee1caa9f159ca6e4dcaacbae439faf5ed9ed77ab70` |

The passkey's key is derived from a fixed test secret and ECDSA signing
is deterministic, so the signature and the secp256r1 instruction are
fixed too. The approval sits at `precompile_index` 0 with `valid_until`
1700000120. The transaction is the secp256r1 instruction followed by the
`withdraw_sol` instruction:

| Value | Bytes |
| --- | --- |
| Instruction data | `91834a8841892a268096980000000000`, the prefix, then `01000000`, one approval, then `8b000000`, the 139 byte client data length, the client data, `00`, the precompile index, and `78f1536500000000`, `valid_until` |
| Secp256r1 instruction data | `01001000ffff5000ffff71004500ffff`, one signature with offsets 16, 80 and 113, a 69 byte message and every index `u16::MAX`, then the signature `39e294d66560250721e568b8036f0de9383f5b6d5e095f7c97b963b00a5112aa0093c6731cea2061fc91b6767dfe7feeae3123b07a1f6c2275d7626a5e4204b5`, the key and the signed message |

### Checks

`approval::approve` first refuses more than `MAX_PASSKEYS` approvals
(`TooManyPasskeys`). For the passkey approvals of an instruction, the
program then reads the instruction itself and each secp256r1 instruction
through the instructions sysvar, and checks, in this order:

1. The program runs at the transaction's top level: the runtime's stack
   height is `TRANSACTION_LEVEL_STACK_HEIGHT`, so no program called it
   (`PasskeyNotTopLevel`). The instruction the instructions sysvar shows
   as current is then the one being executed, which Anchor's entry
   point refuses to run under another program id.

Then for each approval:

2. `valid_until` has not passed: the cluster clock's unix timestamp is
   at most `valid_until` (`PasskeyExpired`).
3. `valid_until` is at most `MAX_APPROVAL_AGE`, 600 seconds, ahead of
   the cluster clock (`PasskeyValidityTooLong`).
4. The instruction data ends with the borsh encoding of the `passkeys`
   it carries (`PasskeyChallengeMismatch`). The challenge is computed
   from what precedes it.
5. The instruction at `precompile_index` exists and belongs to the
   secp256r1 program (`PasskeyPrecompileMissing`). It may come before or
   after the approved instruction.
6. Its data verifies exactly one signature, and the signature, the key
   and the message offsets each name the `u16::MAX` instruction index,
   which means the instruction itself, or its own index, and the key and
   the message lie within its data (`PasskeyPrecompileInvalid`). Offsets
   into another instruction are refused, since the program reads the key
   and the message only from this one.
7. The last 32 bytes of the verified message are
   `sha256(client_data_json)` (`PasskeyMessageMismatch`). The bytes
   before them are the authenticator data.
8. The authenticator data holds at least 37 bytes and its flags byte, at
   offset 32, has the user present bit, `0x01`, set
   (`PasskeyUserNotPresent`).
9. `client_data_json` has a `type` of `webauthn.get`
   (`PasskeyClientDataInvalid`).
10. Its `challenge` is the challenge above (`PasskeyChallengeMismatch`).

The verified key is the approving device, which `approval::approve` then
looks up among the account's devices (`NotDevice`). The runtime itself
refuses the transaction when a secp256r1 instruction holds a signature
that does not verify, so the key, the authenticator data and the client
data hash the program reads are the ones the passkey signed.

The client data is read with a strict minimal reader rather than a full
JSON parser, and only its `type` and `challenge` fields are read. Each
must appear exactly once in the form `"name":"`, with no whitespace,
right after `{` or `,`, and its value runs to the next `"` and must
hold no backslash. A field that is missing, repeated, spaced or
escaped is refused as ambiguous (`PasskeyClientDataInvalid`). Browsers
serialize these fields in this form. The rest of the client data,
including its other fields and whether it is valid JSON, is not checked,
nor are the relying party id hash, the origin and the user verified
flag.

A passkey approval is valid at one nonce and until its `valid_until`.
The nonce rises once per instruction that carries a passkey approval, so
a replayed approval, or any other one signed for the same nonce, no
longer matches the challenge: landing any instruction approved by a
passkey voids every pending approval of the account. An approval whose
transaction failed stays valid until its `valid_until`, at most 600
seconds after it was made, and is refused after that
(`PasskeyExpired`). The 600 seconds leave a client time to gather other
devices' signatures and resend a transaction whose blockhash expired,
while a stale approval soon dies. The cluster clock can lag wall time,
so a client keeps a margin. Approvals by `Ed25519` signers leave the
nonce unchanged.

### Transaction size

A transaction holds at most 1232 bytes, `PACKET_DATA_SIZE`. A passkey
approval is large. With Chrome's client data, which may add an
`other_keys_can_be_added_here` field of about 100 bytes, it takes about
260 bytes of instruction data, and its secp256r1 instruction, with the
signature, the key and the signed message, about 220 more. An
instruction carries at most one (`MAX_PASSKEYS`). A grant lists
recipients or programs, never both (`RecipientsNeedTransferGrant`), so
the longer list bounds its size.

The fee payer must be a funded key. A device key on a hardware wallet
often holds no SOL, and a quorum whose devices hold none needs a relayer
to pay, which adds 96 bytes, its signature and key.

#### Legacy transactions

`browser_quorum_fits_legacy_transaction` in
[passkeys.rs](../programs/account_custody/tests/passkeys.rs) measures
each instruction that needs the threshold, with its largest arguments,
as a legacy transaction approved by the costliest quorum of the highest
threshold, two `Ed25519` signers and one passkey, under browser
conditions: the first signer pays the fee, the origin is
`https://wallet.example.com`, 26 characters, the assertion is not made
in a cross origin frame, the client data has Chrome's extra field, the
authenticator data is 37 bytes with no extensions, and the transaction
has no compute budget instructions and no transfer hook accounts.

| Instruction | Largest arguments | Bytes | Left |
| --- | --- | --- | --- |
| `set_devices` | The largest list that keeps a threshold of 3 | 1101 | 131 |
| `withdraw_sol` | | 933 | 299 |
| `withdraw_token` | | 999 | 233 |
| `issue_grant` | A token mint and 4 recipients, or 4 programs | 1126 | 106 |
| `renew_grant` | 4 recipients, or 4 programs | 1027 | 205 |
| `fund_grant` | | 1132 | 100 |
| `device_call` | An empty call | 904 | 328 |
| `stake_sol` | | 1135 | 97 |
| `deactivate_stake` | | 962 | 270 |
| `withdraw_stake` | | 1003 | 229 |

A legacy transaction fits only while what the following add stays
within what is left:

| Condition | Bytes added |
| --- | --- |
| A longer origin | 1 per character beyond 26. An Android app's origin, `android:apk-key-hash:` and 43 characters, adds 38 |
| A cross origin frame | 14 plus the length of `topOrigin`, for `"crossOrigin":true` and the `topOrigin` field |
| Authenticator extensions | 1 per byte, in the signed message |
| Compute unit limit and price instructions | 52 |
| A fee payer that is not a signing device | 96 |
| An account new to the transaction, such as a transfer hook account or an account of a called instruction | 33. The test transfer hook's 3 accounts add 99 |

So `stake_sol`, `fund_grant` and `issue_grant` with their largest
arguments leave 97, 100 and 106 bytes under browser conditions. A
relayer alone nearly takes them, and a relayer with compute budget
instructions, an Android app origin or the test transfer hook's accounts
exceeds them.

#### Version 0 transactions

Clients should send passkey approvals as version 0 transactions with an
address lookup table that holds the account's static keys: the
instructions sysvar, the account and its vault, the grants and grant
vaults, the mints and token accounts, the system, token and associated
token programs, and transfer hook and called accounts. The transaction
still lists the signers, the fee payer and the programs it invokes
directly, this program, the secp256r1 program and the compute budget
program, since a lookup table can hold none of them. An account loaded
from a table takes 2 bytes instead of 33, and each table 34 bytes. The
challenge is the same as for a legacy transaction, since the
instructions sysvar shows the resolved keys and flags.

`worst_case_quorum_runs_in_v0_transaction_with_lookup_table` in
[passkeys.rs](../programs/account_custody/tests/passkeys.rs) runs each
instruction that needs the threshold with its largest arguments under
two realistic worst cases. A native app does not run in a frame, so an
app origin and a cross origin frame do not occur together:

- Android app: an Android app origin of 64 characters, `crossOrigin`
  false and no `topOrigin`.
- Cross origin frame: a web origin of 64 characters, `crossOrigin` true
  and a `topOrigin` of 64 characters.

Both have two `Ed25519` signers and one passkey, Chrome's extra field,
16 bytes of authenticator extensions, compute unit limit and price
instructions, the test transfer hook's accounts for `withdraw_token` and
`fund_grant`, for `device_call` a system transfer from the grant vault,
and for the staking instructions a stake of 2 SOL at a new index, its
deactivation and the withdrawal of the 2 SOL. The test checks whether
each transaction fits 1232 bytes as a legacy and as a version 0
transaction with a lookup table, paid by the first `Ed25519` signer or
by a relayer. The compute budget instructions add 52 bytes and a
relayer 96 to every transaction.

Android app:

| Instruction | Largest arguments | Legacy, device pays | Version 0, device pays | Legacy, relayer pays | Version 0, relayer pays |
| --- | --- | --- | --- | --- | --- |
| `set_devices` | The largest list that keeps a threshold of 3 | Fits | Fits | Over | Over |
| `withdraw_sol` | | Fits | Fits | Fits | Fits |
| `withdraw_token` | 3 transfer hook accounts | Fits | Fits | Over | Fits |
| `issue_grant` | A token mint and 4 recipients, or 4 programs | Fits | Fits | Over | Over |
| `renew_grant` | 4 recipients, or 4 programs | Fits | Fits | Fits | Fits |
| `fund_grant` | 3 transfer hook accounts | Over | Fits | Over | Fits |
| `device_call` | A system transfer | Fits | Fits | Fits | Fits |
| `stake_sol` | | Over | Fits | Over | Fits |
| `deactivate_stake` | | Fits | Fits | Fits | Fits |
| `withdraw_stake` | | Fits | Fits | Fits | Fits |

Cross origin frame:

| Instruction | Largest arguments | Legacy, device pays | Version 0, device pays | Legacy, relayer pays | Version 0, relayer pays |
| --- | --- | --- | --- | --- | --- |
| `set_devices` | The largest list that keeps a threshold of 3 | Over | Over | Over | Over |
| `withdraw_sol` | | Fits | Fits | Fits | Fits |
| `withdraw_token` | 3 transfer hook accounts | Over | Fits | Over | Fits |
| `issue_grant` | A token mint and 4 recipients, or 4 programs | Over | Fits | Over | Over |
| `renew_grant` | 4 recipients, or 4 programs | Fits | Fits | Over | Over |
| `fund_grant` | 3 transfer hook accounts | Over | Fits | Over | Fits |
| `device_call` | A system transfer | Fits | Fits | Fits | Fits |
| `stake_sol` | | Over | Fits | Over | Fits |
| `deactivate_stake` | | Fits | Fits | Over | Fits |
| `withdraw_stake` | | Fits | Fits | Over | Fits |

As version 0 transactions, `withdraw_sol`, `withdraw_token`,
`fund_grant`, `device_call`, `stake_sol`, `deactivate_stake` and
`withdraw_stake` fit both worst cases with either fee payer, with at
least 119 bytes left for further transfer hook accounts or accounts of
the called instruction, at 2 bytes each.

Six version 0 transactions do not fit. Their size is in their arguments
and the approval, which a lookup table does not shrink. A client fits
them by leaving out the compute budget instructions, which saves 52
bytes, by having a device pay, which saves 96, or by a shorter list:
each recipient or program less saves 32 bytes, each passkey device less
34 and each `Ed25519` device less 33.

| Case | Fee payer | Instruction and list | Version 0 | Over | What fits |
| --- | --- | --- | --- | --- | --- |
| Android app | Relayer | `set_devices` of 8 devices | 1277 | 45 | No compute budget instructions, a device pays, or 2 devices less |
| Android app | Relayer | `issue_grant` of 4 recipients or programs | 1240 | 8 | No compute budget instructions, a device pays, or 3 entries |
| Cross origin frame | Device | `set_devices` of 8 devices | 1259 | 27 | No compute budget instructions, or 7 devices |
| Cross origin frame | Relayer | `set_devices` of 8 devices | 1355 | 123 | A device pays and no compute budget instructions, 4 devices, or no compute budget instructions and 5 devices |
| Cross origin frame | Relayer | `issue_grant` of 4 recipients or programs | 1318 | 86 | A device pays, no compute budget instructions and 2 entries, or 1 entry |
| Cross origin frame | Relayer | `renew_grant` of 4 recipients or programs | 1250 | 18 | No compute budget instructions, a device pays, or 3 entries |

Every other instruction and fee payer fits both worst cases as a
version 0 transaction, and every instruction fits with smaller lists.

No combination locks an account. The approval's cost depends only on
the quorum, at most two `Ed25519` signers and one passkey, and not on
the account's current devices, while `set_devices`'s own size depends on
the new list the devices choose. From a maximal account, 2 `Ed25519` and
6 passkey devices with a threshold of 3, approved by that quorum under
either worst case, `set_devices` lowers the threshold to 1 keeping all 8
devices when a device pays and the compute budget instructions are left
out, at 1129 and 1207 bytes, and shrinks the list to 4 devices keeping
the threshold with a relayer and the compute budget instructions, at
1141 and 1219 bytes. A smaller quorum needs fewer bytes. Test:
`quorum_lowers_threshold_or_shrinks_maximal_device_list_in_one_transaction`
in [passkeys.rs](../programs/account_custody/tests/passkeys.rs).

## Calls

`call_with_grant` and `device_call` forward their remaining accounts, in
order and with their signer and writable flags, to the target program,
mark the grant vault as a signer, and invoke the target with the grant
vault seeds. Neither ever signs with the vault, so a call reaches only
what the grant vault holds. The vault's stake accounts, whose staker and
withdrawer is the vault, are out of a call's reach for the same reason.
A position a call opens in another program belongs to that grant vault,
and no other grant can sign for it.

`device_call` checks only the device approvals, as listed in
[Approvals](#approvals), and that the target is executable and is not
this program (`CallToSelf`). It applies no cap, so the devices can
unwind what an agent opened.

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
lowers `remaining`. A call grant lists no recipients. Any failure
reverts the whole call.

The target cannot call back into this program: the runtime refuses
reentry into a program already on the call stack. The runtime does let
a program call itself, so `device_call` refuses this program as its
target, and a grant can never list it.

## Staking

The threshold of devices stakes the vault's SOL with `stake_sol`,
`deactivate_stake` and `withdraw_stake`. Each takes a stake index, a
`u32` the devices choose, and works on the stake account at the PDA of
the account and that index. The stake account is owned by the stake
program; the program creates it, but the stake program's state, not
this program's, describes it.

`stake_sol` takes `amount` and a vote account. It creates the stake
account with the system program, signed by the vault, which pays
`amount` plus the rent exempt reserve of a stake account, and by the
stake account's seeds. It then initializes it with the vault as both
staker and withdrawer, no lockup and no custodian, and delegates it to
the vote account, signed by the vault as staker. The stake program
checks the vote account and refuses an amount below its minimum
delegation. If the address already holds lamports, which anyone can
send, the vault pays only what it lacks, and the program allocates the
account and assigns it to the stake program, signed by the stake
account's seeds; the lamports already there are staked too. The system
program refuses an address that holds data or belongs to another program
(`AccountAlreadyInUse`), so a stake account is never overwritten.

`deactivate_stake` and `withdraw_stake` take the stake account as an
Anchor `Account<StakeAccount>`, owned by the stake program, at the PDA
of this account and the given index (`ConstraintSeeds`), so neither can
touch another account's stake account or another index. The vault
signs the stake program's `Deactivate` as staker and its `Withdraw` as
withdrawer, and the withdrawal always goes to the vault.

Activation, cooldown, rewards and what can be withdrawn follow the
stake program's own rules. Stake activates over the epochs after
`stake_sol` and cools down over the epochs after `deactivate_stake`.
While any of it is active or cooling down, the stake program refuses a
withdrawal of it (`InsufficientFunds`). Once it is inactive, the
devices withdraw any part, or every lamport, which closes the stake
account and frees its index. Anyone can deactivate a delinquent stake
with the stake program's `DeactivateDelinquent`, which needs no signer,
once its vote account has missed votes for 5 epochs. The stake then
stops earning, and its SOL still withdraws only to the vault.

No instruction changes a stake account's authorities, splits, merges
or redelegates it. The vault is its only authority, and the vault signs
only through these instructions, never in a call: `call_with_grant` and
`device_call` sign with a grant vault. A grant also cannot list the
stake program, the vote program, the config program or the stake config
account (`ForbiddenProgram`).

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
  and reward account. Here the seeds give each owner its own address,
  and the devices stake the vault's SOL through stake accounts whose
  staker and withdrawer is the vault; see [Staking](#staking).
- **Fee bound.** On Cardano a grant spend is paid from the account's
  funds, so the fee counts against the grant's caps. On Solana the
  transaction fee is paid by the fee payer, a signer of the transaction.
  The vault never pays a fee, so a grant needs no fee bound.
- **Reserves.** On Cardano they keep an owner transaction from losing an
  input to an agent spend of the same UTxO. A Solana transaction writes
  to accounts instead of consuming UTxOs, so none are needed.

The program leaves out confidential transfers.
