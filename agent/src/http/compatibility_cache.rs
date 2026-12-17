// SPDX-License-Identifier: AGPL-3.0-or-later
//! The compatibility batch only selects inputs for the native site-data service.
use super::*;
use crate::cookies::manage::Request as CookieRequest;

#[derive(Deserialize)]
#[serde(untagged)]
enum OneOrMany<T> {
    One(T),
    Many(Vec<T>),
}
impl<T> OneOrMany<T> {
    fn values(self) -> Vec<T> {
        match self {
            Self::One(value) => vec![value],
            Self::Many(values) => values,
        }
    }
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Kind {
    LocalStorage,
    IndexedDb,
    CacheStorage,
    HttpCache,
}
#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Action {
    Preview,
    Confirm,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    profile_id: String,
    request_id: String,
    token: Value,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    profile_id: OneOrMany<String>,
    #[serde(rename = "type")]
    kinds: OneOrMany<Kind>,
    origin: String,
    action: Action,
    #[serde(default)]
    ack: bool,
    #[serde(default)]
    plans: Vec<Plan>,
}
struct Target {
    id: String,
    request_id: String,
    request: CookieRequest,
}
pub(in crate::http) struct Command {
    applying: bool,
    targets: Vec<Target>,
}
impl Command {
    pub(super) fn parse(body: Value) -> Result<Self> {
        let input: Input = serde_json::from_value(body)
            .map_err(|_| anyhow::anyhow!("api.compatibilityInvalid"))?;
        let ids = input.profile_id.values();
        let kinds = input.kinds.values();
        let mut unique = std::collections::HashSet::new();
        ensure!(
            (1..=100).contains(&ids.len())
                && ids.iter().all(|id| valid_path_id(id) && unique.insert(id))
                && (1..=4).contains(&kinds.len())
                && kinds.iter().enumerate().all(|(i, kind)| !kinds[..i].contains(kind)),
            "api.compatibilityInvalid"
        );
        let urls = crate::cookies::manage::cookie_urls(std::slice::from_ref(&input.origin))
            .map_err(|_| anyhow::anyhow!("api.compatibilityInvalid"))?;
        let url = &urls[0];
        ensure!(url.path() == "/" && url.query().is_none() && url.fragment().is_none(), "api.compatibilityInvalid");
        let scope = json!({"origin":url.origin().ascii_serialization(),"cookies":false,
            "local_storage":kinds.contains(&Kind::LocalStorage),"indexed_db":kinds.contains(&Kind::IndexedDb),
            "cache_storage":kinds.contains(&Kind::CacheStorage),"http_cache":kinds.contains(&Kind::HttpCache)});
        let applying = input.action == Action::Confirm;
        ensure!(
            if applying { input.ack && input.plans.len() == ids.len() }
            else { !input.ack && input.plans.is_empty() },
            "api.compatibilityInvalid"
        );
        let mut plans = BTreeMap::new();
        let mut requests = std::collections::HashSet::new();
        for plan in input.plans {
            ensure!(
                ids.contains(&plan.profile_id)
                    && uuid::Uuid::parse_str(&plan.request_id).is_ok()
                    && requests.insert(plan.request_id.clone())
                    && !plans.contains_key(&plan.profile_id),
                "api.compatibilityInvalid"
            );
            plans.insert(plan.profile_id.clone(), plan);
        }
        // Parse every native request before the first environment can be touched.
        let mut targets = Vec::with_capacity(ids.len());
        for id in ids {
            let (request_id, request) = if applying {
                let plan = plans.remove(&id).ok_or_else(|| anyhow::anyhow!("api.compatibilityInvalid"))?;
                (plan.request_id, json!({"action":"site_apply","input":scope,"token":plan.token,"ack":true}))
            } else {
                (uuid::Uuid::now_v7().to_string(), json!({"action":"site_plan","input":scope}))
            };
            targets.push(Target { id, request_id, request: serde_json::from_value(request)
                .map_err(|_| anyhow::anyhow!("api.compatibilityInvalid"))? });
        }
        Ok(Self { applying, targets })
    }

    pub(super) fn mutates(&self) -> bool { self.applying }

    pub(super) async fn execute(self, agent: &Arc<Agent>, token_hash: &str) -> Result<ApiResult> {
        let access = workspace::ApiAccess::new(token_hash, vec!["sites:clear"]);
        let mut results = Vec::with_capacity(self.targets.len());
        let mut complete = 0;
        let mut needs_review = false;
        for target in self.targets {
            access.check(agent).await?;
            let result = agent.api_cookie_command(target.id.clone(), target.request,
                target.request_id.clone(), false, access.clone()).await;
            match result {
                Ok(data) => {
                    let ready = if self.applying { data["state"] == "applied" } else { data["can_apply"] == true };
                    complete += usize::from(ready);
                    needs_review |= data["state"] == "needs_review";
                    results.push(json!({"profile_id":target.id,"request_id":target.request_id,
                        "state":if self.applying {data["state"].clone()} else {json!(if ready {"ready"} else {"blocked"})},
                        "status":200,"data":data}));
                }
                Err(error) => {
                    let (status, code) = super::super::operation_problem(&error);
                    let uncertain = matches!(code.as_str(), "ck.outcomeUnknown" | "ck.cleanupFailed" | "ck.alreadyHandled");
                    needs_review |= uncertain;
                    results.push(json!({"profile_id":target.id,"request_id":target.request_id,
                        "state":if uncertain {"needs_review"} else {"failed"},"status":status,"code":code}));
                }
            }
        }
        access.check(agent).await?;
        let state = if needs_review { "needs_review" }
            else if complete == results.len() { if self.applying {"applied"} else {"ready"} }
            else if complete == 0 { if self.applying {"failed"} else {"blocked"} }
            else {"partial"};
        Ok(api_success(json!({"state":state,"results":results})))
    }
}
