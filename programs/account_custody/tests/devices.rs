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

//! Tests for replacing the device list of an account.

mod common;

use account_custody::{CustodyAccount, CustodyError, Device, MAX_DEVICES};
use anchor_lang::prelude::Pubkey;
use common::*;
use solana_signer::Signer;

#[test]
fn second_device_replaces_devices() {
    let mut svm = setup();
    let owner = funded_keypair(&mut svm);
    let second_device = funded_keypair(&mut svm);
    let address = create_account(
        &mut svm,
        &owner,
        ed25519_devices(&[owner.pubkey(), second_device.pubkey()]),
        1,
    );
    let devices = ed25519_devices(&[second_device.pubkey(), Pubkey::new_unique()]);
    let ix = set_devices_ix(&second_device.pubkey(), &address, devices.clone(), 1);

    send(&mut svm, &[ix], &second_device, &[]).expect("set_devices failed");

    let account: CustodyAccount = fetch(&svm, &address);
    assert_eq!(account.devices, devices);
    assert_eq!(account.owner, owner.pubkey());
}

#[test]
fn removed_device_loses_authority() {
    let mut svm = setup();
    let owner = funded_keypair(&mut svm);
    let second_device = funded_keypair(&mut svm);
    let address = create_account(
        &mut svm,
        &owner,
        ed25519_devices(&[owner.pubkey(), second_device.pubkey()]),
        1,
    );
    let ix = set_devices_ix(
        &owner.pubkey(),
        &address,
        ed25519_devices(&[owner.pubkey()]),
        1,
    );
    send(&mut svm, &[ix], &owner, &[]).expect("set_devices failed");
    let ix = set_devices_ix(
        &second_device.pubkey(),
        &address,
        ed25519_devices(&[second_device.pubkey()]),
        1,
    );

    assert_custody_error(
        send(&mut svm, &[ix], &second_device, &[]),
        CustodyError::NotDevice,
    );
}

#[test]
fn owner_can_be_removed() {
    let mut svm = setup();
    let owner = funded_keypair(&mut svm);
    let address = create_account(&mut svm, &owner, ed25519_devices(&[owner.pubkey()]), 1);
    let new_device = funded_keypair(&mut svm);
    let ix = set_devices_ix(
        &owner.pubkey(),
        &address,
        ed25519_devices(&[new_device.pubkey()]),
        1,
    );
    send(&mut svm, &[ix], &owner, &[]).expect("set_devices failed");
    let ix = set_devices_ix(
        &owner.pubkey(),
        &address,
        ed25519_devices(&[owner.pubkey()]),
        1,
    );

    assert_custody_error(send(&mut svm, &[ix], &owner, &[]), CustodyError::NotDevice);
}

#[test]
fn rejects_stranger() {
    let mut svm = setup();
    let owner = funded_keypair(&mut svm);
    let address = create_account(&mut svm, &owner, ed25519_devices(&[owner.pubkey()]), 1);
    let stranger = funded_keypair(&mut svm);
    let ix = set_devices_ix(
        &stranger.pubkey(),
        &address,
        ed25519_devices(&[stranger.pubkey()]),
        1,
    );

    assert_custody_error(
        send(&mut svm, &[ix], &stranger, &[]),
        CustodyError::NotDevice,
    );
}

#[test]
fn accepts_max_devices() {
    let mut svm = setup();
    let owner = funded_keypair(&mut svm);
    let address = create_account(&mut svm, &owner, ed25519_devices(&[owner.pubkey()]), 1);
    let devices: Vec<Device> = (0..MAX_DEVICES)
        .map(|_| Device::Ed25519(Pubkey::new_unique()))
        .collect();
    let ix = set_devices_ix(&owner.pubkey(), &address, devices.clone(), 1);

    send(&mut svm, &[ix], &owner, &[]).expect("set_devices failed");

    let account: CustodyAccount = fetch(&svm, &address);
    assert_eq!(account.devices, devices);
}

#[test]
fn rejects_empty_devices() {
    let mut svm = setup();
    let owner = funded_keypair(&mut svm);
    let address = create_account(&mut svm, &owner, ed25519_devices(&[owner.pubkey()]), 1);
    let ix = set_devices_ix(&owner.pubkey(), &address, vec![], 1);

    assert_custody_error(send(&mut svm, &[ix], &owner, &[]), CustodyError::NoDevices);
}

#[test]
fn rejects_too_many_devices() {
    let mut svm = setup();
    let owner = funded_keypair(&mut svm);
    let address = create_account(&mut svm, &owner, ed25519_devices(&[owner.pubkey()]), 1);
    let devices = (0..=MAX_DEVICES)
        .map(|_| Device::Ed25519(Pubkey::new_unique()))
        .collect();
    let ix = set_devices_ix(&owner.pubkey(), &address, devices, 1);

    assert_custody_error(
        send(&mut svm, &[ix], &owner, &[]),
        CustodyError::TooManyDevices,
    );
}

#[test]
fn rejects_duplicate_devices() {
    let mut svm = setup();
    let owner = funded_keypair(&mut svm);
    let address = create_account(&mut svm, &owner, ed25519_devices(&[owner.pubkey()]), 1);
    let device = Pubkey::new_unique();
    let ix = set_devices_ix(
        &owner.pubkey(),
        &address,
        ed25519_devices(&[device, owner.pubkey(), device]),
        1,
    );

    assert_custody_error(
        send(&mut svm, &[ix], &owner, &[]),
        CustodyError::DuplicateDevice,
    );
}
