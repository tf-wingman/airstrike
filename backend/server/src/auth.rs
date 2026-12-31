//! Authentication identifies a principal. Membership for each operation is
//! checked independently by the Target-scoped storage transaction.

use airstrike_model::Me;
use anyhow::{Result, ensure};
use axum::http::{
    HeaderMap,
    header::{AUTHORIZATION, HOST, ORIGIN},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use subtle::ConstantTimeEq;
use url::{Position, Url};
use uuid::Uuid;

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Principal {
    pub id: Uuid,
    pub name: String,
    #[serde(default)]
    pub admin: bool,
    pub token_sha256: String,
    /// Exact server origins where requests without credentials share this identity.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub open_access: Vec<String>,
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
            open_access: Vec::new(),
        };
        (record, token)
    }
}

pub struct Auth {
    users: Vec<(Me, [u8; 32])>,
    // Host (including non-default port) -> exact origin and principal index.
    open: BTreeMap<String, (String, usize)>,
}

impl Auth {
    pub fn new(principals: &[Principal]) -> Result<Self> {
        let mut users = Vec::new();
        let mut open = BTreeMap::new();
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
            ensure!(
                principal.open_access.is_empty() || open.is_empty(),
                "Only one principal can provide open access"
            );
            for origin in &principal.open_access {
                let url = Url::parse(origin)?;
                let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
                ensure!(
                    (url.scheme() == "https" || (local && url.scheme() == "http"))
                        && !origin.contains('*')
                        && url.origin().ascii_serialization() == *origin,
                    "Open access needs an exact HTTPS or loopback HTTP origin without a path"
                );
                let host = &url[Position::BeforeHost..Position::AfterPort];
                ensure!(
                    open.insert(host.to_owned(), (origin.clone(), users.len()))
                        .is_none(),
                    "Duplicate open access host and port"
                );
            }
            users.push((
                Me {
                    id: principal.id,
                    name: name.to_owned(),
                    admin: principal.admin,
                },
                hash,
            ));
        }
        ensure!(!users.is_empty(), "Configure at least one principal");
        Ok(Self { users, open })
    }

    pub fn principals(&self) -> impl Iterator<Item = &Me> {
        self.users.iter().map(|(me, _)| me)
    }

    // Anyone who can reach this listener can send a matching Host. These checks
    // limit browser requests from other sites, not access by network clients.
    pub(crate) fn open_principal(&self, headers: &HeaderMap) -> Option<&Me> {
        if self.open.is_empty() || headers.contains_key(AUTHORIZATION) {
            return None;
        }
        let mut hosts = headers.get_all(HOST).iter();
        let host = hosts.next()?.to_str().ok()?.to_ascii_lowercase();
        let (origin, index) = self.open.get(&host)?;
        let mut origins = headers.get_all(ORIGIN).iter();
        let mut sites = headers.get_all("sec-fetch-site").iter();
        if hosts.next().is_some()
            || origins.next().is_some_and(|v| v != origin.as_str())
            || origins.next().is_some()
            || sites
                .next()
                .is_some_and(|v| v != "same-origin" && v != "none")
            || sites.next().is_some()
        {
            return None;
        }
        Some(&self.users[*index].0)
    }

    pub fn identify(&self, headers: &HeaderMap) -> Option<Me> {
        if !headers.contains_key(AUTHORIZATION) {
            return self.open_principal(headers).cloned();
        }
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
        self.users
            .iter()
            .find_map(|(me, hash)| bool::from(hash.ct_eq(&actual)).then(|| me.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_access_shares_one_existing_identity_only_on_configured_origins() {
        let (mut user, _) = Principal::issue("Operator".into(), true);
        let (other, token) = Principal::issue("Viewer".into(), false);
        let mut headers = HeaderMap::new();
        headers.insert(HOST, "server.example:8484".parse().unwrap());
        assert!(
            Auth::new(std::slice::from_ref(&user))
                .unwrap()
                .identify(&headers)
                .is_none()
        );
        user.open_access = vec![
            "https://server.example:8484".into(),
            "http://[::1]:8484".into(),
        ];
        let auth = Auth::new(&[other.clone(), user.clone()]).unwrap();
        assert_eq!(auth.identify(&headers).unwrap().id, user.id);
        headers.insert(ORIGIN, "https://server.example:8484".parse().unwrap());
        headers.insert("sec-fetch-site", "same-origin".parse().unwrap());
        assert_eq!(auth.identify(&headers).unwrap().id, user.id);
        for (name, value) in [
            ("host", "other.example:8484"),
            ("host", "server.example"),
            ("origin", "null"),
            ("origin", "https://server.example:8443"),
            ("origin", "http://server.example:8484"),
            ("sec-fetch-site", "same-site"),
            ("sec-fetch-site", "cross-site"),
            ("authorization", "Bearer invalid"),
        ] {
            let mut blocked = headers.clone();
            blocked.insert(name, value.parse().unwrap());
            assert!(auth.identify(&blocked).is_none(), "{name} {value}");
        }
        for name in ["host", "origin", "sec-fetch-site"] {
            let mut duplicate = headers.clone();
            duplicate.append(name, headers[name].clone());
            assert!(auth.identify(&duplicate).is_none());
        }
        headers.insert(AUTHORIZATION, format!("Bearer {token}").parse().unwrap());
        assert_eq!(auth.identify(&headers).unwrap().id, other.id);
        headers.clear();
        assert!(auth.identify(&headers).is_none());
        headers.insert(HOST, "[::1]:8484".parse().unwrap());
        assert_eq!(auth.identify(&headers).unwrap().id, user.id);
    }

    #[test]
    fn open_access_refuses_ambiguous_or_insecure_origins() {
        let (mut user, _) = Principal::issue("Operator".into(), true);
        for bad in [
            "*",
            "https://*.example",
            "http://server.example",
            "https://user@server.example",
            "https://server.example/",
            "https://server.example?a",
            "https://server.example#test",
            "ftp://server.example",
        ] {
            user.open_access = vec![bad.into()];
            assert!(Auth::new(std::slice::from_ref(&user)).is_err(), "{bad}");
        }
        user.open_access = vec![
            "http://localhost:8484".into(),
            "https://localhost:8484".into(),
        ];
        assert!(Auth::new(std::slice::from_ref(&user)).is_err());
        user.open_access.pop();
        let (mut other, _) = Principal::issue("Viewer".into(), false);
        other.open_access = vec!["https://server.example".into()];
        assert!(Auth::new(&[user, other]).is_err());
    }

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
