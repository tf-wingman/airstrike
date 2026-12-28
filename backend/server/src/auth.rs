//! Authentication identifies a principal. Membership for each operation is
//! checked independently by the Target-scoped storage transaction.

use airstrike_model::Me;
use anyhow::{Result, ensure};
use axum::http::{HeaderMap, header::AUTHORIZATION};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use subtle::ConstantTimeEq;
use uuid::Uuid;

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Principal {
    pub id: Uuid,
    pub name: String,
    #[serde(default)]
    pub admin: bool,
    pub token_sha256: String,
}

impl Principal {
    /// The secret is returned only to its creator, for writing to a private file.
    pub fn issue(name: String, admin: bool) -> (Self, String) {
        let mut bytes = [0; 32];
        bytes[..16].copy_from_slice(Uuid::new_v4().as_bytes());
        bytes[16..].copy_from_slice(Uuid::new_v4().as_bytes());
        let token = format!("as_{}", URL_SAFE_NO_PAD.encode(bytes));
        let record = Self {
            id: Uuid::now_v7(),
            name,
            admin,
            token_sha256: hex::encode(Sha256::digest(token.as_bytes())),
        };
        (record, token)
    }
}

pub struct Auth(Vec<(Me, [u8; 32])>);

impl Auth {
    pub fn new(principals: &[Principal]) -> Result<Self> {
        let mut all = Vec::new();
        let mut ids = BTreeSet::new();
        let mut tokens = BTreeSet::new();
        for principal in principals {
            let mut hash = [0; 32];
            ensure!(
                hex::decode_to_slice(&principal.token_sha256, &mut hash).is_ok(),
                "Each principal needs a SHA-256 token digest"
            );
            ensure!(
                !principal.id.is_nil() && ids.insert(principal.id) && tokens.insert(hash),
                "Principals require unique IDs and tokens"
            );
            let name = principal.name.trim();
            ensure!(
                !name.is_empty() && name.len() <= 128 && !name.chars().any(char::is_control),
                "A principal needs a short, printable display name"
            );
            all.push((
                Me {
                    id: principal.id,
                    name: name.to_owned(),
                    admin: principal.admin,
                },
                hash,
            ));
        }
        ensure!(!all.is_empty(), "Configure at least one principal");
        Ok(Self(all))
    }

    pub fn principals(&self) -> impl Iterator<Item = &Me> {
        self.0.iter().map(|(me, _)| me)
    }

    pub fn identify(&self, headers: &HeaderMap) -> Option<Me> {
        let mut values = headers.get_all(AUTHORIZATION).iter();
        let (scheme, token) = values.next()?.to_str().ok()?.split_once(' ')?;
        if values.next().is_some()
            || !scheme.eq_ignore_ascii_case("bearer")
            || !(32..=512).contains(&token.len())
            || !token.bytes().all(|b| b.is_ascii_graphic())
        {
            return None;
        }
        let actual: [u8; 32] = Sha256::digest(token.as_bytes()).into();
        self.0
            .iter()
            .find_map(|(me, hash)| bool::from(hash.ct_eq(&actual)).then(|| me.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_unambiguous_bearer_token_identifies_a_principal() {
        let (user, token) = Principal::issue("Ava".into(), false);
        let (other, unknown) = Principal::issue("Noah".into(), true);
        let auth = Auth::new(std::slice::from_ref(&user)).unwrap();
        assert!(!toml::to_string(&user).unwrap().contains(&token));
        assert_ne!(user.token_sha256, other.token_sha256);
        let mut headers = HeaderMap::new();
        assert!(auth.identify(&headers).is_none());
        for bad in [
            format!("Bearer {unknown}"),
            format!("Basic {token}"),
            format!("Bearer  {token}"),
        ] {
            headers.insert(AUTHORIZATION, bad.parse().unwrap());
            assert!(auth.identify(&headers).is_none());
        }
        let valid = format!("bearer {token}");
        headers.insert(AUTHORIZATION, valid.parse().unwrap());
        let me = auth.identify(&headers).unwrap();
        assert_eq!(me.id, user.id);
        assert!(!me.admin);
        headers.append(AUTHORIZATION, valid.parse().unwrap());
        assert!(auth.identify(&headers).is_none());
    }

    #[test]
    fn a_digest_cannot_name_two_principals() {
        let (first, _) = Principal::issue("One".into(), false);
        let mut second = first.clone();
        second.id = Uuid::now_v7();
        second.admin = true;
        assert!(Auth::new(&[first, second]).is_err());
    }
}
