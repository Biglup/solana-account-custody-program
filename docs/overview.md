# Overview

The account custody program gives a user one permanent vault address
that several keys control, and lets the user hand bounded, revocable
spending rights to agents. It is an Anchor program and the Solana
counterpart of the
[Cardano account custody contract](https://github.com/Biglup/cardano-account-custody-contract).

## The problem

A plain Solana wallet ties funds to one key. Losing the key loses the
funds, and rotating it means moving every balance to a new address. A
key also cannot be shared in part: anyone who holds it can spend
everything.

Agents need narrower rights. An agent may pay invoices or settle
subscriptions on the user's behalf. The user wants to cap what it can
move, stop it at a fixed time, restrict where funds go, and cut it off
at once without moving any funds.

The program solves both problems on chain:

- The **vault** address never changes. Funds stay there while the user
  adds and removes **devices**. A device is a Solana key or a
  **passkey**, so the user can control the account from a phone or a
  browser.
- The account needs a **threshold** of its devices to approve
  each sensitive action, such as a withdrawal or a new grant. Any one
  device can still stop agents and recover a grant vault's funds.
  Losing a device costs nothing while the threshold of devices remains.
- An **agent** holds a **grant**: a permission for one grantee key to
  move one asset, bounded by caps, an expiry and a recipient list. A
  grant with a period refills its cap every period, for a daily or
  weekly budget. The program checks it on every spend, and any device
  can revoke it in one transaction.
- A **call grant** lets the agent call a few listed programs, such as
  exchanges, instead of transferring. Each call grant has its own
  **grant vault**, funded by devices, which signs the calls. The vault
  itself never signs a call, so a call grant puts at risk at most
  everything its grant vault holds, including positions it owns in other
  programs, and the caps bound each call's net outflow.
- The threshold of devices can **stake** the vault's SOL. Each stake
  account has the vault as staker and withdrawer, so only the devices
  can withdraw its SOL, which always returns to the vault. The devices
  deactivate it, and so can anyone once its validator has missed votes
  for 5 epochs. No grant or call can reach it.

## Actors and authority

| Action | Who may do it |
| --- | --- |
| Create the account | The owner key, which must be one of the initial devices, as a Solana key |
| Deposit SOL or tokens of SPL Token or Token-2022 to the vault | Anyone |
| Withdraw SOL or tokens to any destination | The threshold of devices |
| Replace the device list and the threshold | The threshold of devices |
| Issue or renew a grant | The threshold of devices |
| Fund a grant vault, call any program with a grant vault as signer | The threshold of devices |
| Stake the vault's SOL, deactivate a stake account, withdraw from it to the vault | The threshold of devices |
| Close a grant, revoke every grant, sweep a grant vault back to the vault | Any one device, whatever the threshold |
| Spend under a transfer grant, or call under a call grant, within its bounds | The grantee of that grant |
| Pay the rent of a new account, grant or grant vault token account, or a transaction fee | Any payer, which gains no authority |
| Read an account's state and grants | Anyone |

A **device** is an Ed25519 key, a Solana key that approves by signing
the transaction, or a **passkey**, a WebAuthn credential whose P-256 key
approves with an assertion that the transaction's secp256r1 signature
verification checks. A passkey approval signs a challenge bound to the
account, the instruction with its accounts, their signer and writable
flags and its arguments, the
account's **nonce** and a `valid_until` at most 10 minutes ahead. The
nonce rises with every instruction approved by a passkey, so an
approval works once, and landing any such instruction voids every other
approval made for the old nonce.

The **threshold** is the number of distinct devices that must approve a
sensitive instruction. An instruction carries up to three device
signers and one passkey approval, since a second passkey approval would
not fit the largest instructions in one transaction. The threshold is
therefore at most one passkey device plus 3 Ed25519 devices, and at
most 3. Its costliest quorum, two Ed25519 signers and a passkey, fits
every instruction in a legacy transaction only under browser
conditions, so clients send passkey approvals as version 0 transactions
with an address lookup table; even then the largest `set_devices`,
`issue_grant` and `renew_grant` need some optional parts left out in
the worst cases, as [Design](design.md#transaction-size) measures. An account of passkeys only has a
threshold of 1: any one of its passkeys acts alone. A device that
approves twice counts once, and a signer that is not a device counts
for nothing.
Closing a grant, revoking every grant and sweeping a grant vault need
one device, so stopping agents and returning a grant vault's funds to
the vault never waits for a quorum.

The **owner** is the key the account address is derived from. It is a
Solana key and must sign the creation. After creation it is one device
like any other, and the threshold of devices can remove it, leaving
passkeys only if the user wants.

A **grantee** is a key named in a grant. It holds no other authority. A
device that is not the grantee cannot spend or call under the grant.

A grant is a **transfer grant** when its program list is empty and a
**call grant** otherwise. A transfer grant spends from the vault with
`spend_sol` or `spend_token` and cannot call. A call grant is always a
token grant. It calls with `call_with_grant` from its grant vault and
cannot transfer, so it lists no recipients.

To trade SOL, the devices issue a call grant for the native mint, wrapped
SOL. The vault's associated token account for the native mint must
exist; anyone can create it with the associated token account program.
The devices send it lamports with `withdraw_sol`, and anyone then calls
SPL Token `SyncNative`, which needs no signer. `fund_grant` then moves
the wrapped SOL to the grant vault. Swept wrapped SOL returns to that
token account. To unwrap it, the devices withdraw it with
`withdraw_token` to a token account they control and close that account.

A **payer** signs only to pay. It may differ from the owner, the device
or the grantee. An instruction approved by passkeys alone needs a payer
as its only signer.

## Grant lifecycle

```mermaid
stateDiagram-v2
    [*] --> Spendable: issue_grant
    Spendable --> Spendable: spend_sol, spend_token or call_with_grant
    Spendable --> Spendable: renew_grant
    Expired --> Spendable: renew_grant
    Spendable --> Expired: clock passes expires_at
    Spendable --> Revoked: revoke_all_grants
    Expired --> Revoked: revoke_all_grants
    Spendable --> Closed: close_grant
    Expired --> Closed: close_grant
    Revoked --> Closed: close_grant
    Closed --> [*]
```

- **Issue.** The threshold of devices creates the grant at the
  account's next grant id, under the account's current generation,
  with its full cap remaining and its first period starting at the
  issue time.
- **Spend.** The grantee moves funds out of the vault. Each spend lowers
  the remaining cap by the amount. Only a refill or a renewal raises it.
- **Refill.** A grant with a period above zero refills its remaining
  cap to its cap once a whole period has passed since the current
  period started. A grant with a period of zero never refills.
- **Call.** Under a call grant the grantee calls a listed program with
  the grant vault as signer. Each call lowers the remaining cap by the
  net outflow of the grant's mint from the grant vault.
- **Renew.** The threshold of devices gives a live grant, expired or
  not, new caps, a new period, a new expiry, new recipients and new
  programs, sets its remaining cap to the new cap and starts a new
  period at the renewal time. The grant keeps its id, grantee, mint,
  generation and grant vault, and stays a transfer grant or a call
  grant. A revoked grant cannot be renewed.
- **Live.** A grant is live while its generation equals the account's
  generation. Expiry is a separate rule: a live grant is spendable only
  at or before its `expires_at`.
- **Revoke.** Any one device calls `revoke_all_grants`, which raises
  the account's generation. Every grant issued before it is dead at
  once, whatever its id.
- **Close.** Any one device calls `close_grant`, which deletes one
  grant, live or not, and moves its rent to the vault. The grant id is
  never issued again. Its grant vault remains. Any one device sweeps it
  with `sweep_grant_vault`, and the threshold of devices unwinds what it
  holds with `device_call`.

To change a grant's grantee or asset, or to turn a transfer grant into
a call grant or the reverse, one device closes it and the threshold of
devices issues a new one.

## Bounds

| Bound | Value |
| --- | --- |
| Devices per account | 1 to 8, no duplicates. Each an Ed25519 key or a passkey, its 33 byte compressed P-256 key. The owner is an Ed25519 device at creation |
| Threshold | 1 to the approvals the devices can give: one passkey device plus up to 3 Ed25519 devices, at most 3. Set at creation and by `set_devices` |
| Approvals | The distinct Ed25519 devices among the `device`, `second_device` and `third_device` signers of one instruction, at most 3, plus the passkey device of at most 1 valid passkey approval |
| Passkey approval | A WebAuthn assertion with the user present flag over the challenge of the instruction, its accounts, the account, the account's nonce and the approval's `valid_until`, whose signature a secp256r1 instruction of the same transaction verifies from its own data. The instruction runs at the transaction's top level. Valid at one nonce only, and only until `valid_until`, which is at most 600 seconds ahead of the clock |
| Transaction size | A transaction holds at most 1232 bytes. Approved by two Ed25519 signers, the first paying the fee, and one passkey with browser client data, every instruction that needs the threshold fits a legacy transaction with its largest arguments, with 97 bytes left for `stake_sol`, 100 for `fund_grant` and 106 for `issue_grant`. Passkey approvals should use a version 0 transaction with an address lookup table of the static keys. Under the realistic worst cases, an Android app origin of 64 characters or a cross origin frame with origin and top origin of 64 characters each, with compute budget instructions and 16 bytes of authenticator extensions, `withdraw_sol`, `withdraw_token` and `fund_grant` with transfer hook accounts, `device_call`, `stake_sol`, `deactivate_stake` and `withdraw_stake` measure 918 to 1113 bytes with either fee payer. `set_devices` of 8 devices with a relayer or in a cross origin frame, `issue_grant` of 4 recipients or programs with a relayer and `renew_grant` of 4 with a relayer in a cross origin frame take 1240 to 1355 bytes, so a client leaves out the compute budget instructions, has a device pay or sends a shorter list. From any account, `set_devices` can lower the threshold or shrink the device list in one transaction. The fee payer must be a funded key |
| Recipients per grant | 0 to 4, no duplicates. An empty list allows any recipient. A call grant lists none |
| Programs per grant | 0 to 4, no duplicates. An empty list makes a transfer grant, which allows no calls. Only a token grant may list programs, which makes it a call grant |
| Forbidden programs | A grant cannot list the system program, SPL Token, Token-2022, the associated token account program, the BPF loaders, the custody program itself, the stake program, the vote program, the config program or the stake config account |
| Per call cap and cap at issue or renewal | Greater than zero. The per call cap must not exceed the cap |
| Period at issue or renewal | 0, which never refills, or at least 60 seconds |
| Refill | Before a spend or a call checks the caps, when the period is above zero and the current unix timestamp is at or after `last_reset + period`: the remaining cap is set to the cap and `last_reset` advances by `period * ((now - last_reset) / period)`, the whole periods passed. Unused cap does not carry over |
| Expiry at issue or renewal | Later than the current unix timestamp |
| Renewal | Only a live grant, expired or not. The grant keeps its grantee, mint and kind: a transfer grant renews with no programs, a call grant with at least one |
| Spend amount | Greater than zero, at most the per call cap and at most the remaining cap |
| Spend and call time | At or before the expiry |
| Asset | `spend_sol` needs a SOL transfer grant, `spend_token` a transfer grant for the same mint |
| Call outflow | The net outflow of the grant's mint from the grant vault, at most the per call cap and at most the remaining cap. No lamports and no other mint may leave the grant vault |
| Recipient | For `spend_sol` the destination address, for `spend_token` the owner of the destination token account. Not checked on calls |
| Token program | SPL Token or Token-2022, the program of the mint, for `withdraw_token`, `spend_token`, `fund_grant` and `sweep_grant_vault`. A call checks grant vault token accounts of both |
| Transfer fee | The caps count the amount that leaves the vault or grant vault. The recipient receives that amount less the Token-2022 transfer fee |
| Transfer hook | The caller passes the hook program, its validation account and its extra accounts as remaining accounts. A hook that fails makes the whole transfer fail |
| Confidential transfers | Not supported |
| Stake index | Any `u32` whose stake account address holds no data and is owned by the system program. The system program refuses an address in use (`AccountAlreadyInUse`). Lamports already at a free address stay in the stake account and are staked with it. An index is free again once its stake account is emptied |
| Stake amount | At least the stake program's minimum delegation. The vault pays the amount and the stake account's rent exempt reserve, less what the address already holds |
| Stake authority | The vault is staker and withdrawer, with no lockup and no custodian. No instruction changes either authority |
| Stake withdrawal | Only to the vault, and only lamports the stake program frees: none while the stake is active or cooling down. Withdrawing every lamport closes the stake account |

## Further reading

- [Design](design.md): accounts, seeds, instructions and the mapping
  from the Cardano contract.
- [ADR 0002](adr/0002-contract-calls-through-grant-vaults.md): why calls
  are signed by a grant vault per grant.
- [Security](security.md): the threat model, the trust assumptions and
  the known limitations.
