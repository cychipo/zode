use std::sync::Arc;

use credentials_provider::CredentialsProvider;
use gpui::AsyncApp;
use zode_sync::DEK_LEN;
use zode_sync::keystore::{account_entry_url, delete_account_entry, read_account_entry};

use crate::env_dek::EnvDek;

/// The keychain entries this crate owns, one per account:
/// `zode://env-key/<user id>`.
///
/// Separate from `zode://sync-key` because the two keys have different
/// lifetimes: rotating env access after losing a laptop must not force every
/// machine to re-enter a recovery key for settings as well.
///
/// The bare URL is the entry every account used to share; it is only read, to
/// move its owner's key into their own entry.
const KEYCHAIN_URL: &str = "zode://env-key";

/// Reads the stored env key, if there is one and it is `user_id`'s.
///
/// Follows `zode_sync::keystore`: an unreadable keychain means "no key", not
/// "error". A locked keychain, a Linux box with no libsecret, and a payload
/// from an older format all mean the same thing to the user — the key will be
/// unwrapped from the server again — and none should stop the editor.
pub async fn read(
    credentials: &Arc<dyn CredentialsProvider>,
    user_id: &str,
    cx: &AsyncApp,
) -> Option<EnvDek> {
    let payload = match read_account_entry(
        credentials,
        KEYCHAIN_URL,
        user_id,
        DEK_LEN,
        "env key",
        cx,
    )
    .await
    {
        Ok(payload) => payload?,
        Err(error) => {
            log::warn!("could not read the env key from the keychain: {error}");
            return None;
        }
    };
    let bytes: [u8; DEK_LEN] = payload.as_slice().try_into().ok()?;
    Some(EnvDek::from_bytes(bytes))
}

/// Persists the env key in `user_id`'s own entry.
pub async fn write(
    credentials: &Arc<dyn CredentialsProvider>,
    user_id: &str,
    env_dek: &EnvDek,
    cx: &AsyncApp,
) -> anyhow::Result<()> {
    let url = account_entry_url(KEYCHAIN_URL, user_id)?;
    credentials
        .write_credentials(&url, user_id, env_dek.expose(), cx)
        .await
}

/// Removes `user_id`'s env key, here and in the entry accounts used to share.
///
/// Unlike [`read`], a failure here IS returned. Deleting the key is how a user
/// revokes this machine's access to their stored environment files, and
/// reporting success while it is still in the keychain would be a lie with
/// security consequences.
pub async fn delete(
    credentials: &Arc<dyn CredentialsProvider>,
    user_id: &str,
    cx: &AsyncApp,
) -> anyhow::Result<()> {
    delete_account_entry(credentials, KEYCHAIN_URL, user_id, cx).await
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::Mutex;

    use gpui::TestAppContext;

    use super::*;

    /// Entries by URL, as the OS keychains hold them.
    #[derive(Default)]
    struct FakeKeychain {
        entries: Mutex<HashMap<String, (String, Vec<u8>)>>,
    }

    impl FakeKeychain {
        fn entry(&self, url: &str) -> Option<(String, Vec<u8>)> {
            self.entries
                .lock()
                .expect("the fake keychain is not poisoned")
                .get(url)
                .cloned()
        }

        fn insert(&self, url: &str, owner: &str, payload: &[u8]) {
            self.entries
                .lock()
                .expect("the fake keychain is not poisoned")
                .insert(url.into(), (owner.into(), payload.to_vec()));
        }
    }

    impl CredentialsProvider for FakeKeychain {
        fn read_credentials<'a>(
            &'a self,
            url: &'a str,
            _cx: &'a AsyncApp,
        ) -> Pin<Box<dyn Future<Output = anyhow::Result<Option<(String, Vec<u8>)>>> + 'a>> {
            Box::pin(async move { Ok(self.entry(url)) })
        }

        fn write_credentials<'a>(
            &'a self,
            url: &'a str,
            username: &'a str,
            password: &'a [u8],
            _cx: &'a AsyncApp,
        ) -> Pin<Box<dyn Future<Output = anyhow::Result<()>> + 'a>> {
            Box::pin(async move {
                self.insert(url, username, password);
                Ok(())
            })
        }

        fn delete_credentials<'a>(
            &'a self,
            url: &'a str,
            _cx: &'a AsyncApp,
        ) -> Pin<Box<dyn Future<Output = anyhow::Result<()>> + 'a>> {
            Box::pin(async move {
                self.entries
                    .lock()
                    .expect("the fake keychain is not poisoned")
                    .remove(url);
                Ok(())
            })
        }
    }

    const KEY_A: [u8; DEK_LEN] = [0x1a; DEK_LEN];
    const KEY_B: [u8; DEK_LEN] = [0x2b; DEK_LEN];

    #[gpui::test]
    async fn two_accounts_each_keep_their_own_env_key(cx: &mut TestAppContext) {
        let keychain = Arc::new(FakeKeychain::default());
        let credentials: Arc<dyn CredentialsProvider> = keychain.clone();
        let async_cx = cx.to_async();

        write(
            &credentials,
            "user-a",
            &EnvDek::from_bytes(KEY_A),
            &async_cx,
        )
        .await
        .expect("the fake keychain takes writes");
        write(
            &credentials,
            "user-b",
            &EnvDek::from_bytes(KEY_B),
            &async_cx,
        )
        .await
        .expect("the fake keychain takes writes");

        assert_eq!(
            read(&credentials, "user-a", &async_cx)
                .await
                .map(|key| key.kid()),
            Some(EnvDek::from_bytes(KEY_A).kid()),
            "writing B's env key lost A's"
        );
        assert_eq!(
            keychain.entry("zode://env-key/user-b"),
            Some(("user-b".into(), KEY_B.to_vec()))
        );
    }

    #[gpui::test]
    async fn the_shared_env_key_entry_moves_only_for_its_owner(cx: &mut TestAppContext) {
        let keychain = Arc::new(FakeKeychain::default());
        keychain.insert(KEYCHAIN_URL, "user-a", &KEY_A);
        let credentials: Arc<dyn CredentialsProvider> = keychain.clone();
        let async_cx = cx.to_async();

        assert!(read(&credentials, "user-b", &async_cx).await.is_none());
        assert!(
            keychain.entry(KEYCHAIN_URL).is_some(),
            "another account's read removed A's key"
        );

        assert!(read(&credentials, "user-a", &async_cx).await.is_some());
        assert_eq!(
            keychain.entry("zode://env-key/user-a"),
            Some(("user-a".into(), KEY_A.to_vec()))
        );
        assert_eq!(keychain.entry(KEYCHAIN_URL), None);
    }

    /// Deleting revokes this machine's access, so a key this account left in
    /// the shared entry must go too, or the next read would move it back.
    #[gpui::test]
    async fn a_deleted_env_key_does_not_come_back_from_the_shared_entry(cx: &mut TestAppContext) {
        let keychain = Arc::new(FakeKeychain::default());
        keychain.insert(KEYCHAIN_URL, "user-a", &KEY_A);
        let credentials: Arc<dyn CredentialsProvider> = keychain.clone();
        let async_cx = cx.to_async();
        write(
            &credentials,
            "user-a",
            &EnvDek::from_bytes(KEY_B),
            &async_cx,
        )
        .await
        .expect("the fake keychain takes writes");

        delete(&credentials, "user-a", &async_cx)
            .await
            .expect("the fake keychain takes deletes");

        assert!(
            read(&credentials, "user-a", &async_cx).await.is_none(),
            "the deleted env key came back"
        );
    }
}
