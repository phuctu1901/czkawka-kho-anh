use std::{
    sync::{Arc, atomic::AtomicBool},
    thread,
    time::Duration,
};

use kho_anh_backup::{ACCOUNT_REFRESH_TOKEN, Authenticator, BackupError, Endpoints, MemorySecretStore, SecretStore};

use crate::{Harness, NEVER, fake::FakeDrive, oauth_client, sign_in};

fn signed_out(fake: &FakeDrive) -> (Arc<MemorySecretStore>, Authenticator) {
    let secrets = Arc::new(MemorySecretStore::new());
    let auth = Authenticator::new(oauth_client(), Endpoints::with_base(&fake.base_url), secrets.clone());
    (secrets, auth)
}

#[test]
fn loopback_sign_in_with_pkce_stores_refresh_token_and_reads_account() {
    let harness = Harness::new();
    assert!(harness.auth.is_signed_in().unwrap());
    assert!(
        harness
            .secrets
            .get(ACCOUNT_REFRESH_TOKEN)
            .unwrap()
            .unwrap()
            .starts_with("refresh-")
    );

    let account = harness.drive.about(&NEVER).unwrap();
    assert_eq!(account.email, "owner@example.com");
    assert_eq!(
        (account.used_bytes, account.limit_bytes),
        (Some(1_048_576), Some(214_748_364_800))
    );
    assert_eq!(harness.fake.refreshes(), 0, "the token from sign-in is reused");
}

#[test]
fn access_token_is_refreshed_when_drive_answers_401() {
    let harness = Harness::new();
    harness.drive.about(&NEVER).unwrap();
    harness.fake.expire_access_tokens();
    harness.drive.about(&NEVER).unwrap();
    assert_eq!(harness.fake.refreshes(), 1);
    harness.drive.about(&NEVER).unwrap();
    assert_eq!(harness.fake.refreshes(), 1, "the refreshed token is cached");
}

#[test]
fn restart_uses_the_stored_refresh_token() {
    let harness = Harness::new();
    let restarted = harness.new_client(crate::fast_retry(3), 256 * 1024);
    assert_eq!(restarted.about(&NEVER).unwrap().email, "owner@example.com");
    assert_eq!(harness.fake.refreshes(), 1);
}

#[test]
fn revoked_refresh_token_requires_sign_in_again() {
    let harness = Harness::new();
    harness.fake.revoke_refresh_tokens();
    assert!(matches!(harness.drive.about(&NEVER), Err(BackupError::SignInRequired)));
    assert!(!harness.auth.is_signed_in().unwrap(), "the dead token is removed");
    assert!(matches!(harness.drive.about(&NEVER), Err(BackupError::SignInRequired)));

    sign_in(&harness.fake, &harness.auth).unwrap();
    assert_eq!(harness.drive.about(&NEVER).unwrap().email, "owner@example.com");
}

#[test]
fn sign_out_revokes_and_forgets_the_token() {
    let harness = Harness::new();
    harness.auth.sign_out().unwrap();
    assert!(!harness.auth.is_signed_in().unwrap());
    assert!(harness.fake.lock().refresh_tokens.is_empty(), "revoked at the server");
    assert!(matches!(harness.auth.access_token(), Err(BackupError::SignInRequired)));
}

#[test]
fn consent_denied_is_reported() {
    let fake = FakeDrive::start();
    let (secrets, auth) = signed_out(&fake);
    let pending = auth.begin_sign_in().unwrap();
    let url = url::Url::parse(pending.authorization_url()).unwrap();
    let state = url
        .query_pairs()
        .find(|(key, _)| key == "state")
        .unwrap()
        .1
        .into_owned();
    let callback = format!("{}/?error=access_denied&state={state}", pending.redirect_uri());
    let browser = thread::spawn(move || ureq::get(&callback).call().is_ok());
    let result = pending.complete(Duration::from_secs(10), &NEVER);
    assert!(browser.join().unwrap());
    assert!(matches!(result, Err(BackupError::SignIn(reason)) if reason == "access_denied"));
    assert_eq!(secrets.get(ACCOUNT_REFRESH_TOKEN).unwrap(), None);
}

#[test]
fn forged_callbacks_without_the_state_are_ignored() {
    let fake = FakeDrive::start();
    let (secrets, auth) = signed_out(&fake);
    let pending = auth.begin_sign_in().unwrap();
    let redirect = pending.redirect_uri().to_owned();
    let browser = thread::spawn(move || {
        let forged = ureq::get(&format!("{redirect}/?code=stolen&state=guess"))
            .config()
            .http_status_as_error(false)
            .build()
            .call();
        let favicon = ureq::get(&format!("{redirect}/favicon.ico"))
            .config()
            .http_status_as_error(false)
            .build()
            .call();
        (forged.unwrap().status().as_u16(), favicon.unwrap().status().as_u16())
    });
    let result = pending.complete(Duration::from_millis(600), &NEVER);
    assert_eq!(browser.join().unwrap(), (404, 404));
    assert!(matches!(result, Err(BackupError::SignIn(reason)) if reason.contains("timed out")));
    assert_eq!(secrets.get(ACCOUNT_REFRESH_TOKEN).unwrap(), None);
    assert_eq!(
        fake.count("POST", "/token"),
        0,
        "no code exchange for a forged callback"
    );
}

#[test]
fn wrong_pkce_verifier_is_rejected_by_the_token_endpoint() {
    let fake = FakeDrive::start();
    let (_, auth) = signed_out(&fake);
    let pending = auth.begin_sign_in().unwrap();
    let url = url::Url::parse(pending.authorization_url()).unwrap();
    let state = url
        .query_pairs()
        .find(|(key, _)| key == "state")
        .unwrap()
        .1
        .into_owned();
    // The code is bound to another challenge, as if it had been issued to a different client.
    fake.issue_code("code-x", "not-the-challenge");
    let callback = format!("{}/?code=code-x&state={state}", pending.redirect_uri());
    let browser = thread::spawn(move || ureq::get(&callback).call().is_ok());
    let result = pending.complete(Duration::from_secs(10), &NEVER);
    assert!(browser.join().unwrap());
    assert!(matches!(result, Err(BackupError::SignIn(_))));
    assert!(!auth.is_signed_in().unwrap());
}

#[test]
fn waiting_for_the_browser_can_be_stopped() {
    let fake = FakeDrive::start();
    let (_, auth) = signed_out(&fake);
    let pending = auth.begin_sign_in().unwrap();
    assert!(matches!(
        pending.complete(Duration::from_secs(30), &AtomicBool::new(true)),
        Err(BackupError::Stopped)
    ));
}
