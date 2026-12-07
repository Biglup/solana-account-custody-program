# Deploy

How to build the program reproducibly, deploy it to devnet with a
chosen upgrade authority, hand that authority to a multisig or give it
up, and check that the deployed binary matches the source. The same
steps work on any cluster that meets the
[prerequisites](#cluster-prerequisites). The program is unaudited and
not deployed to mainnet.

Commands run from the workspace root with Anchor 1.2.2 and the Agave
Solana CLI. `<PROGRAM_ID>` is the program id, `<COMMIT>` the commit
deployed.

## What is deployed

Only `account_custody` is deployed. The workspace also holds two test
programs, `test_dex`, a deliberately hostile exchange, and `test_hook`,
a transfer hook. The tests load them into LiteSVM, and they must never
be deployed to any cluster.

`anchor build` writes `test_dex.so` and `test_hook.so` next to
`account_custody.so` in `target/deploy`, and `anchor deploy` without
`-p` deploys every program of the workspace. So:

- Every command below deploys `account_custody` alone, through
  `scripts/deploy.sh`, with `-p account_custody` or with the path of
  `account_custody.so`.
- [Anchor.toml](../Anchor.toml) lists only `account_custody` under
  `[programs.devnet]`, and a cluster added later lists only it too.
- [scripts/deploy.sh](../scripts/deploy.sh) deploys
  `target/verifiable/account_custody.so` with `anchor program deploy`,
  passing its own arguments on, after
  [scripts/deploy-check.sh](../scripts/deploy-check.sh) refuses any that
  name a test program.
- Anchor.toml runs the check as its `pre-deploy` hook. Before
  `anchor deploy` does anything, the check reads the command line and
  refuses it unless the subcommand is `deploy`, it names
  `account_custody` and it names neither test program. So
  `anchor test --skip-local-validator`, `anchor test` against a cluster
  and a bare `anchor deploy` are refused, which is fine because the
  tests run in LiteSVM. `anchor program deploy` runs no hooks.

```sh
$ scripts/deploy-check.sh deploy -p test_dex
deploy-check: refused `anchor deploy -p test_dex`: deploy account_custody
alone, with scripts/deploy.sh or anchor deploy -p account_custody
```

[deploy.rs](../programs/account_custody/tests/deploy.rs) tests the
check, also as the hook of an `anchor` process, that `scripts/deploy.sh`
runs it, that Anchor.toml lists no test program outside localnet and
runs the check, and that `test_dex` targets the program id
`account_custody` declares.

## Keys

A deployment uses three keys. Keep each one out of the repository.

| Key | Role |
| --- | --- |
| Payer | The wallet, `--provider.wallet`. Pays the fees and the rent of the buffer and the program data. |
| Program keypair | Its public key is the program id. Signs only the first deploy. |
| Upgrade authority | Signs upgrades and authority changes. Defaults to the payer, which a deployment should avoid. |

`solana-keygen new -o <FILE>` creates a keypair and
`solana-keygen pubkey <FILE>` prints its public key.

Passkey approvals do not bind the cluster. Deploying to several clusters
under one program id lets an approval seen on one be replayed on another
for an account with the same owner key and passkey; see
[Security](security.md#known-limitations).

The program id in `declare_id!` is
`CcG6jJHBxDhy2VmHBCyM2LQVobA4vCUNyaZbefLZEXdH`. Deploying at that
address needs its keypair, which is not in the repository. Deploying
with any other keypair means [changing the program id](#changing-the-program-id)
first, because the program refuses to run at an address other than
the one it declares.

The payer needs the rent of the program data and, while the deploy
writes it, of a buffer of the same size. `solana rent <BYTES>` gives
the rent for a size, and `solana balance --url devnet <ADDRESS>` the
payer's balance.

## Cluster prerequisites

The program needs, on the target cluster:

- **The secp256r1 precompile**, feature
  `srremy31J5Y25FrAApwVb9kZcfXbusYMMsvTK9aWv5q` (SIMD-0075). Passkey
  approvals verify their signatures with it. Without it, every
  instruction approved by a passkey fails.
- **SBPF v3 deployment.** `anchor build` passes `--arch v3` to
  `cargo build-sbf` by default, so the binary is SBPF v3. The feature id
  depends on the Agave version, so look it up by name.
- **SPL Token, Token-2022, the associated token account program and the
  stake program** at their standard addresses. Every public cluster has
  them.

```sh
solana feature status srremy31J5Y25FrAApwVb9kZcfXbusYMMsvTK9aWv5q --url devnet
solana feature status --display-all --url devnet | grep -i sbpf
```

Both must show `active`.

## Changing the program id

The program id is written in several places. Changing it means
changing all of them in one commit:

1. Put the new program keypair at
   `target/deploy/account_custody-keypair.json`, or pass it with
   `--program-keypair` when deploying.
2. `declare_id!` in
   [lib.rs](../programs/account_custody/src/lib.rs) and
   `[programs.localnet]` and `[programs.devnet]` in Anchor.toml.
   `anchor keys sync -p account_custody` writes the public key of
   `target/deploy/account_custody-keypair.json` to `declare_id!` and to
   the section of the configured cluster; run it again with
   `--provider.cluster devnet` for the devnet section.
3. `CUSTODY_PROGRAM_ID` in
   [constants.rs](../programs/test_dex/src/constants.rs) of `test_dex`,
   which copies the id so that its `reenter` instruction calls the
   custody program. `test_dex_targets_account_custody` fails until it
   matches.
4. The TypeScript client, whose generated code embeds the program
   address. Rebuild, then regenerate:

   ```sh
   anchor build --ignore-keys
   cd clients/ts
   npm run generate
   ```

5. The program's passkey test vector, whose challenge derives from the
   program id: the program id and expected challenge in
   `challenge_matches_test_vector` in
   [passkey.rs](../programs/account_custody/src/passkey.rs) and in the
   test vector table under [Challenge](design.md#challenge) in Design.
6. The client vector, whose challenge and addresses derive from the
   program id: the expected values in
   [passkeys.rs](../programs/account_custody/tests/passkeys.rs),
   [vector.test.ts](../clients/ts/test/vector.test.ts) and the
   [client vector](design.md#client-vector) in Design.
7. The program id in the README.

`grep -rn <OLD_PROGRAM_ID> --exclude-dir=target --exclude-dir=node_modules .`
lists what is left. Then build and run every test.

Accounts derive from the program id, so accounts made under the old id
stay with the old program.

## Verifiable build

```sh
anchor build --verifiable -p account_custody
```

`--verifiable` builds inside Docker, so Docker must be running. The
image is `quay.io/ottersec/anchor:v<VERSION>`, with the version from
`anchor_version` in Anchor.toml, here `quay.io/ottersec/anchor:v1.2.2`;
`--docker-image` overrides it. The workspace is mounted in the
container and built with `cargo build-sbf` and the same platform tools
and architecture as a normal build. The binary lands in
`target/verifiable/account_custody.so`. `-p account_custody` builds only
the custody program, so no test program has a verifiable binary.

The build is meant to give the same bytes for the same commit on any
machine. Record its hash with the commit:

```sh
sha256sum target/verifiable/account_custody.so
```

On macOS, use `shasum -a 256` in place of `sha256sum`, here and below.

## Deploy to devnet

Deploy the verifiable binary with the chosen keys:

```sh
scripts/deploy.sh \
  --provider.cluster devnet \
  --provider.wallet <PAYER_KEYPAIR> \
  --program-keypair <PROGRAM_KEYPAIR> \
  --upgrade-authority <UPGRADE_AUTHORITY_KEYPAIR>
```

The script runs the check on its arguments, then
`anchor program deploy target/verifiable/account_custody.so` with them.
Without `--program-keypair`, the program keypair is
`target/deploy/account_custody-keypair.json`. The deploy also uploads
the IDL as program metadata; `--no-idl` skips it. If the program already
exists, the same command upgrades it, signed by the upgrade authority.

`anchor deploy -p account_custody --verifiable --provider.cluster devnet`
deploys the same binary, but with the wallet as upgrade authority.

Check the result:

```sh
anchor program show <PROGRAM_ID> --provider.cluster devnet
```

It shows the program data address and the upgrade authority.

## Upgrade authority

Whoever holds the upgrade authority can replace the program for every
account, and the new code can sign for every vault (see
[Security](security.md#trust-assumptions)). Once the deploy is checked,
hand the authority to a multisig or give it up.

**To a new authority.** Both the current and the new authority sign, so
a wrong address cannot take the program:

```sh
anchor program set-upgrade-authority <PROGRAM_ID> \
  --provider.cluster devnet \
  --upgrade-authority <UPGRADE_AUTHORITY_KEYPAIR> \
  --new-upgrade-authority <PUBKEY> \
  --new-upgrade-authority-signer <KEYPAIR>
```

`<KEYPAIR>` is the new authority's keypair, and the command fails if its
public key is not `<PUBKEY>`.

**To a multisig.** A multisig vault, such as a Squads vault, has no
keypair and cannot sign. Only the current authority signs:

```sh
anchor program set-upgrade-authority <PROGRAM_ID> \
  --provider.cluster devnet \
  --upgrade-authority <UPGRADE_AUTHORITY_KEYPAIR> \
  --new-upgrade-authority <VAULT_PUBKEY> \
  --skip-new-upgrade-authority-signer-check
```

The check is skipped, so nothing confirms the address. A wrong address
loses the authority for good. Copy `<VAULT_PUBKEY>` from the multisig's
own interface, confirm it twice before sending, and check it with
`anchor program show` afterwards. For Squads, it is the vault address,
not the multisig account.

**Immutable.** `--final` removes the upgrade authority. No one can
upgrade or close the program afterwards, including to fix a bug:

```sh
anchor program set-upgrade-authority <PROGRAM_ID> \
  --provider.cluster devnet \
  --upgrade-authority <UPGRADE_AUTHORITY_KEYPAIR> \
  --final
```

`anchor program deploy --final` deploys and makes the program immutable
in one step. The Solana CLI equivalent is
`solana program set-upgrade-authority` with `--url devnet`, which also
takes `--upgrade-authority` and `--final`. Its
`--new-upgrade-authority` takes the new authority's keypair, which then
signs. For a multisig vault, it takes `<VAULT_PUBKEY>` with
`--skip-new-upgrade-authority-signer-check`.

`anchor program show <PROGRAM_ID> --provider.cluster devnet` shows the
new authority, or `None (immutable)` once the program is final.

## Verifying the deployed binary

Anyone can check that a deployed program is the source at a commit.
Check out the commit, rebuild it with
[the verifiable build](#verifiable-build), dump the program data and
compare:

```sh
git checkout <COMMIT>
anchor build --verifiable -p account_custody
solana program dump --url devnet <PROGRAM_ID> deployed.so
size=$(wc -c < target/verifiable/account_custody.so)
head -c "$size" deployed.so | sha256sum
sha256sum target/verifiable/account_custody.so
tail -c +"$((size + 1))" deployed.so | tr -d '\0' | wc -c
```

The two hashes must be equal, and the last command must print `0`: the
program data can be longer than the binary, and the rest must be zero
bytes. `anchor program dump <PROGRAM_ID> deployed.so --provider.cluster devnet`
writes the same file. Then check the upgrade authority with
`anchor program show`: a match proves what runs now, and only an
immutable program or a trusted authority keeps it so.
