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
  adds and removes **devices**.
- Any device has full authority over the account. Losing one device
  costs nothing while another remains.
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

## Actors and authority

| Action | Who may do it |
| --- | --- |
| Create the account | The owner key, which must be one of the initial devices |
| Deposit SOL or tokens of SPL Token or Token-2022 to the vault | Anyone |
| Withdraw SOL or tokens to any destination | Any device |
| Replace the device list | Any device |
| Issue, renew or close a grant, revoke every grant | Any device |
| Fund or sweep a grant vault, call any program with a grant vault as signer | Any device |
| Spend under a transfer grant, or call under a call grant, within its bounds | The grantee of that grant |
| Pay the rent of a new account, grant or grant vault token account, or a transaction fee | Any payer, which gains no authority |
| Read an account's state and grants | Anyone |

The **owner** is the key the account address is derived from. After
creation it is one device like any other, and a device can remove it.

A **grantee** is a key named in a grant. It holds no other authority. A
device that is not the grantee cannot spend or call under the grant.

A grant is a **transfer grant** when its program list is empty and a
**call grant** otherwise. A transfer grant spends from the vault with
`spend_sol` or `spend_token` and cannot call. A call grant is always a
token grant. It calls with `call_with_grant` from its grant vault and
cannot transfer. Its recipient list does not apply to calls.

To trade SOL, a device issues a call grant for the native mint, wrapped
SOL. The vault's associated token account for the native mint must
exist; anyone can create it with the associated token account program.
A device sends it lamports with `withdraw_sol`, and anyone then calls
SPL Token `SyncNative`, which needs no signer. `fund_grant` then moves
the wrapped SOL to the grant vault. Swept wrapped SOL returns to that
token account. To unwrap it, a device withdraws it with `withdraw_token`
to a token account the device controls and closes that account.

A **payer** signs only to pay. It may differ from the owner, the device
or the grantee.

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

- **Issue.** A device creates the grant at the account's next grant id,
  under the account's current generation, with its full cap remaining
  and its first period starting at the issue time.
- **Spend.** The grantee moves funds out of the vault. Each spend lowers
  the remaining cap by the amount. Only a refill or a renewal raises it.
- **Refill.** A grant with a period above zero refills its remaining
  cap to its cap once a whole period has passed since the current
  period started. A grant with a period of zero never refills.
- **Call.** Under a call grant the grantee calls a listed program with
  the grant vault as signer. Each call lowers the remaining cap by the
  net outflow of the grant's mint from the grant vault.
- **Renew.** A device gives a live grant, expired or not, new caps, a
  new period, a new expiry, new recipients and new programs, sets its
  remaining cap to the new cap and starts a new period at the renewal
  time. The grant keeps its id, grantee, mint, generation
  and grant vault, and stays a transfer grant or a call grant. A revoked
  grant cannot be renewed.
- **Live.** A grant is live while its generation equals the account's
  generation. Expiry is a separate rule: a live grant is spendable only
  at or before its `expires_at`.
- **Revoke.** `revoke_all_grants` raises the account's generation. Every
  grant issued before it is dead at once, whatever its id.
- **Close.** `close_grant` deletes one grant, live or not, and moves its
  rent to the vault. The grant id is never issued again. Its grant vault
  remains, and devices sweep it with `sweep_grant_vault` or unwind what
  it holds with `device_call`.

To change a grant's grantee or asset, or to turn a transfer grant into
a call grant or the reverse, a device closes it and issues a new one.

## Bounds

| Bound | Value |
| --- | --- |
| Devices per account | 1 to 8, no duplicates |
| Recipients per grant | 0 to 8, no duplicates. An empty list allows any recipient |
| Programs per grant | 0 to 4, no duplicates. An empty list makes a transfer grant, which allows no calls. Only a token grant may list programs, which makes it a call grant |
| Forbidden programs | A grant cannot list the system program, SPL Token, Token-2022, the associated token account program, the BPF loaders or the custody program itself |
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

## Further reading

- [Design](design.md): accounts, seeds, instructions and the mapping
  from the Cardano contract.
- [ADR 0002](adr/0002-contract-calls-through-grant-vaults.md): why calls
  are signed by a grant vault per grant.
- [Security](security.md): the threat model, the trust assumptions and
  the known limitations.
