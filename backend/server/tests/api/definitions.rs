use super::*;

/// Exercise the public example without its demo pacing.
pub(super) fn document_cases() -> Value {
    let mut definition: Value =
        serde_json::from_str(include_str!("../../../../examples/document-checks.json")).unwrap();
    for case in definition["cases"].as_array_mut().unwrap() {
        for step in case["steps"].as_array_mut().unwrap() {
            assert_eq!(step["task"]["kind"], "echo");
            step["task"]["delay_ms"] = json!(0);
        }
    }
    definition
}

impl App {
    pub(super) async fn save(&self, path: &str, revision: i32, definition: Value) -> Result<Value> {
        self.json(
            write(
                Request::put(format!("{path}/definition")),
                &self.owner,
                Uuid::now_v7(),
            ),
            json!({"definition":definition,"reason":"Import example","revision":revision}),
            StatusCode::OK,
        )
        .await
    }

    pub(super) async fn post(
        &self,
        path: &str,
        input: Value,
        expected: StatusCode,
    ) -> Result<Value> {
        self.json(
            write(Request::post(path), &self.owner, Uuid::now_v7()),
            input,
            expected,
        )
        .await
    }
}

#[tokio::test]
async fn direct_corrections_protect_only_the_changed_drafts() -> Result<()> {
    with_app(async |app| {
        let path = app.target("Authoring").await?;
        let mut definition = document_cases();
        definition["hosts"][0]["origin"] = json!("inferred");
        definition["dimensions"][0]["origin"] = json!("approved");
        definition["campaigns"][0]["origin"] = json!("inferred");
        definition["actions"][0]["origin"] = json!("approved");
        definition["behaviors"][0]["origin"] = json!("inferred");
        definition["cases"][0]["origin"] = json!("inferred");
        definition["cases"][1]["origin"] = json!("inferred");
        let base = app.save(&path, 1, definition).await?;
        let mut next = base["definition"].clone();
        next["hosts"][0]["name"] = json!("Dedicated local worker");
        next["dimensions"][0]["name"] = json!("Effective role");
        next["actions"][0]["name"] = json!("Submit document");
        next["behaviors"][0]["name"] = json!("Editor sees confirmation");
        next["cases"][0]["name"] = json!("Edit and verify");
        next["cases"][1]["origin"] = json!("approved");
        let saved = app.save(&path, 2, next).await?;
        let edited = &saved["definition"];
        assert_eq!(edited["hosts"][0]["origin"], "manual");
        assert_eq!(edited["dimensions"][0]["origin"], "manual");
        assert_eq!(edited["campaigns"][0]["origin"], "inferred");
        assert_eq!(edited["actions"][0]["origin"], "manual");
        assert_eq!(edited["behaviors"][0]["origin"], "manual");
        assert_eq!(edited["cases"][0]["origin"], "manual");
        assert_eq!(edited["cases"][1]["origin"], "approved");
        let old = app
            .get(&format!("{path}/revisions/2"), &app.owner, StatusCode::OK)
            .await?;
        assert_eq!(old, base["definition"]);
        Ok(())
    })
    .await
}

#[tokio::test]
async fn preview_loses_authority_after_a_revision_but_history_survives() -> Result<()> {
    with_app(async |app| {
        let path = app.target("Document check").await?;
        let initial = app.save(&path, 1, document_cases()).await?;
        let scope = json!({"campaign":"viewer","host":"local"});
        let preview = app
            .post(&format!("{path}/preview"), scope.clone(), StatusCode::OK)
            .await?;
        assert_eq!(preview["revision"], 2);
        assert_eq!(preview["assignments"].as_array().unwrap().len(), 1);

        let mut edit = document_cases();
        edit["behaviors"][0]["name"] = json!("Changed behavior label");
        app.save(&path, 2, edit).await?;
        app.post(
            &format!("{path}/runs"),
            json!({"scope":scope,"digest":preview["digest"]}),
            StatusCode::CONFLICT,
        )
        .await?;
        assert_eq!(
            app.get(&format!("{path}/runs"), &app.owner, StatusCode::OK)
                .await?,
            json!([])
        );
        let old = app
            .get(&format!("{path}/revisions/2"), &app.owner, StatusCode::OK)
            .await?;
        assert_eq!(old, initial["definition"]);

        let change = || {
            write(
                Request::put(format!("{path}/definition")),
                &app.owner,
                Uuid::now_v7(),
            )
        };
        app.json(
            change(),
            json!({"revision":2,"definition":{},"reason":"stale edit"}),
            StatusCode::CONFLICT,
        )
        .await?;
        for malformed in [
            json!([]),
            json!({"hosts":[{"key":"localhost","password":"untrusted"}]}),
            json!({"programs":[{"key":"result_collector","name":"Replacement"}]}),
        ] {
            app.json(
                change(),
                json!({"revision":3,"definition":malformed,"reason":"invalid edit"}),
                StatusCode::UNPROCESSABLE_ENTITY,
            )
            .await?;
        }
        let current = app.get(&path, &app.owner, StatusCode::OK).await?;
        assert_eq!(current["target"]["revision"], 3);
        assert_eq!(
            current["definition"]["behaviors"][0]["name"],
            "Changed behavior label"
        );
        Ok(())
    })
    .await
}

#[tokio::test]
async fn bound_hosts_stay_dedicated_and_only_an_owner_can_enroll_one() -> Result<()> {
    with_app(async |app| {
        let first = app.target("First").await?;
        let second = app.target("Second").await?;
        app.grant(&first, "operator").await?;
        let body =
            json!({"revision":1,"definition":document_cases(),"reason":"Request local worker"});
        let change = |path: &str, actor: &str| {
            write(
                Request::put(format!("{path}/definition")),
                actor,
                Uuid::now_v7(),
            )
        };
        app.json(
            change(&first, &app.member),
            body.clone(),
            StatusCode::FORBIDDEN,
        )
        .await?;
        app.json(change(&first, &app.owner), body.clone(), StatusCode::OK)
            .await?;
        app.json(change(&second, &app.owner), body, StatusCode::CONFLICT)
            .await?;

        let key = Uuid::now_v7();
        let probe = || write(Request::post(format!("{first}/probe")), &app.member, key);
        let input = json!({"host":"local"});
        let verified = app.json(probe(), input.clone(), StatusCode::OK).await?;
        assert_eq!(verified["available"], true);
        assert_eq!(
            app.json(probe(), input.clone(), StatusCode::OK).await?,
            verified
        );
        app.grant(&first, "viewer").await?;
        app.json(probe(), input, StatusCode::FORBIDDEN).await?;
        let bindings = app
            .get(&format!("{first}/bindings"), &app.member, StatusCode::OK)
            .await?;
        assert_eq!(bindings[0]["key"], "local");
        assert!(bindings[0].get("identity").is_none());

        let mut released = document_cases();
        released["hosts"][0]["binding"] = json!("");
        app.save(&first, 2, released).await?;
        app.save(&second, 1, document_cases()).await?;
        Ok(())
    })
    .await
}

fn product_definition() -> Value {
    let mut def = document_cases();
    let matrix = &mut def["matrices"][0];
    matrix.as_object_mut().unwrap().remove("variants");
    matrix["product"] = json!({
        "default":"required",
        "columns":{"action:audit":{"intent":"off"}},
        "overrides":[{"config":{"role":"viewer"},"cells":{
            "action:save":{"expected":{"text":"Refuse changes","behaviors":["refused"]}}
        }}]
    });
    def
}

#[tokio::test]
async fn preview_product_preserves_picks_and_requires_a_separate_current_revision_save()
-> Result<()> {
    with_app(async |app| {
        let path = app.target("Generate a product").await?;
        app.grant(&path, "viewer").await?;
        let mut original = document_cases();
        original["dimensions"][0]["values"]
            .as_array_mut()
            .unwrap()
            .push(json!("guest"));
        app.save(&path, 1, original.clone()).await?;
        let endpoint = format!("{path}/matrix/generate");
        let body = json!({"revision":2,"matrix":"editing","default":"off"});
        let member = write(Request::post(&endpoint), &app.member, Uuid::now_v7());
        app.json(member, body.clone(), StatusCode::FORBIDDEN)
            .await?;
        let outsider = write(Request::post(&endpoint), &app.outsider, Uuid::now_v7());
        app.json(outsider, body.clone(), StatusCode::NOT_FOUND)
            .await?;
        let review = app.post(&endpoint, body.clone(), StatusCode::OK).await?;
        assert_eq!(review["added"], 1);
        assert_eq!(
            review["totals"],
            json!({"rows":3,"required":5,"not_applicable":1,"off":3,"undecided":0})
        );
        assert_eq!(review["matrix"]["variants"], json!([]));
        assert_eq!(review["matrix"]["product"]["default"], "off");
        let mut another = body.clone();
        another["default"] = json!("required");
        let dense = app.post(&endpoint, another, StatusCode::OK).await?;
        assert_eq!(dense["totals"]["required"], 8);
        assert_eq!(
            dense["matrix"]["product"]["overrides"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        original["matrices"][0] = review["matrix"].clone();
        app.save(&path, 2, original).await?;
        app.post(&endpoint, body.clone(), StatusCode::CONFLICT)
            .await?;
        let mut current = body;
        current["revision"] = json!(3);
        app.post(&endpoint, current, StatusCode::UNPROCESSABLE_ENTITY)
            .await?;
        Ok(())
    })
    .await
}

#[tokio::test]
async fn draft_matrix_pages_validate_without_writing_a_revision() -> Result<()> {
    with_app(async |app| {
        let path = app.target("Draft pages").await?;
        let endpoint = format!("{path}/matrix/preview");
        let body = json!({"definition":product_definition(),"query":{
            "revision":1,"matrix":"editing","offset":0,"limit":1
        }});
        let page = app.post(&endpoint, body.clone(), StatusCode::OK).await?;
        assert_eq!(page["rows"].as_array().unwrap().len(), 1);
        assert_eq!(page["totals"]["rows"], 2);
        let mut invalid = body.clone();
        invalid["definition"]["matrices"][0]["columns"][0] = json!("action:unknown");
        app.post(&endpoint, invalid, StatusCode::UNPROCESSABLE_ENTITY)
            .await?;
        app.save(&path, 1, document_cases()).await?;
        app.post(&endpoint, body, StatusCode::CONFLICT).await?;
        Ok(())
    })
    .await
}

#[tokio::test]
async fn read_a_pinned_matrix_page_from_the_target_revision() -> Result<()> {
    with_app(async |app| {
        let path = app.target("Product pages").await?;
        let saved = app.save(&path,1,product_definition()).await?;
        assert_eq!(saved["definition"]["matrices"][0]["variants"],json!([]));
        app.save(&path,2,document_cases()).await?;
        let query = json!({"revision":2,"matrix":"editing","offset":1,"limit":1,"columns":["action:save","action:audit"]});
        let endpoint = format!("{path}/matrix/page");
        let page = app.post(&endpoint,query.clone(),StatusCode::OK).await?;
        assert_eq!(page["total"],2);
        assert_eq!(page["rows"],json!([{"config":{"role":"viewer"},"cells":{
            "action:save":{"intent":"required","expected":{"text":"Refuse changes","behaviors":["refused"]}},
            "action:audit":{"intent":"off"}
        }}]));
        let outsider = write(Request::post(endpoint),&app.outsider,Uuid::now_v7());
        app.json(outsider,query,StatusCode::NOT_FOUND).await?;
        Ok(())
    }).await
}

#[tokio::test]
async fn case_links_are_scoped_to_the_target_revision_and_viewer_access() -> Result<()> {
    with_app(async |app| {
        let path = app.target("Linked cases").await?;
        app.grant(&path, "viewer").await?;
        app.save(&path,1,product_definition()).await?;
        app.save(&path,2,document_cases()).await?;
        let endpoint = format!("{path}/matrix/cases");
        let query = json!({"revision":2,"matrix":"editing","case":"viewer-save","offset":0});
        let member = write(Request::post(&endpoint),&app.member,Uuid::now_v7());
        let page = app.json(member,query.clone(),StatusCode::OK).await?;
        assert_eq!(page["revision"],2);
        assert_eq!(page["links"].as_array().unwrap().len(),2);
        assert_eq!(page["links"][0],json!({"matrix":"editing","case":"viewer-save","behavior":"refused","config":{"role":"viewer"}}));
        let outsider = write(Request::post(&endpoint),&app.outsider,Uuid::now_v7());
        app.json(outsider,query,StatusCode::NOT_FOUND).await?;
        let explicit=app.post(&endpoint,json!({"revision":3,"offset":0}),StatusCode::OK).await?;
        assert_eq!(explicit["links"],json!([]));
        Ok(())
    }).await
}

#[tokio::test]
async fn matrix_patches_are_atomic_replayable_and_never_expand_the_target() -> Result<()> {
    with_app(async |app| {
        let path = app.target("Edit product").await?;
        let mut definition = product_definition();
        definition["matrices"][0]["origin"] = json!("inferred");
        app.save(&path, 1, definition).await?;
        let endpoint = format!("{path}/matrix/cells");
        let body = json!({"revision":2,"reason":"Review two cells","edits":[
            {"matrix":"editing","config":{"role":"editor"},"column":"action:save","from":"required","intent":"off"},
            {"matrix":"editing","config":{"role":"viewer"},"column":"action:save","from":"required",
             "expected":{"text":"Preserve the current document"}}
        ]});
        let mut invalid = body.clone();
        invalid["edits"][1]["from"] = json!("off");
        app.post(&endpoint, invalid, StatusCode::UNPROCESSABLE_ENTITY).await?;
        let id = Uuid::now_v7();
        let request = || write(Request::post(&endpoint), &app.owner, id);
        let saved = app.json(request(), body.clone(), StatusCode::OK).await?;
        assert_eq!(saved["target"]["revision"], 3);
        let matrix = &saved["definition"]["matrices"][0];
        assert_eq!(matrix["origin"], "manual");
        assert_eq!(matrix["variants"], json!([]));
        assert_eq!(matrix["product"]["overrides"][0]["cells"]["action:save"], json!({"intent":"off"}));
        assert_eq!(matrix["product"]["overrides"][1]["cells"]["action:save"]["expected"], json!({"text":"Preserve the current document"}));
        assert_eq!(app.json(request(), body.clone(), StatusCode::OK).await?, saved);
        app.post(&endpoint, body, StatusCode::CONFLICT).await?;
        let plan = app.post(&format!("{path}/preview"), json!({"matrix":"editing"}), StatusCode::OK).await?;
        assert!(plan["obligations"].as_array().unwrap().iter().any(|o|
            o["disposition"] == "unspecified" && o["expected"] == "Preserve the current document"
        ));
        Ok(())
    }).await
}
