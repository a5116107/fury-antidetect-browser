// SPDX-License-Identifier: AGPL-3.0-or-later
use super::*;
fn step(action:Action)->Step { Step{id:uuid::Uuid::now_v7().to_string(),label:"Step".into(),action} }
fn input(name:&str,kind:Type)->Input { Input{name:name.into(),label:name.into(),kind,required:true,default:None} }
fn graph()->Graph { Graph{inputs:vec![input("url",Type::Text)],outputs:vec![],steps:vec![step(Action::Navigate{url:"{{url}}".into()})],..Default::default()} }
fn invocation(id:&str,version:u32)->Invocation { Invocation{id:id.into(),version,bindings:BTreeMap::from([("url".into(),json!("https://example.invalid/"))]),..Default::default()} }
fn code(result:anyhow::Result<impl Sized>)->String { result.err().unwrap().downcast_ref::<crate::ipc::Coded>().unwrap().code.into() }

#[test]
fn draft_can_be_incomplete_but_publish_validates_the_actual_graph() {
    let mut library=Library::default();
    let id=library.save_draft("",0,"Empty","",Graph::default()).unwrap();
    assert_eq!(code(library.publish(&id,1)),"wf.empty");
    library.save_draft(&id,1,"Valid","",graph()).unwrap();
    assert_eq!(library.publish(&id,2).unwrap(),1);
    assert_eq!(library.publish(&id,3).unwrap(),1,"Unchanged graph does not create a redundant version");
    assert_eq!(code(library.save_draft(&id,1,"Stale","",graph())),"wf.changed");
}
#[test]
fn scheduled_definition_is_immutable_and_published_numbers_are_never_reused() {
    let mut library=Library::default();let id=library.save_draft("",0,"Flow","",graph()).unwrap();
    library.publish(&id,1).unwrap();let pinned=library.pin(invocation(&id,1)).unwrap();
    let mut changed=graph();changed.steps.push(step(Action::Wait{milliseconds:5}));
    library.save_draft(&id,2,"Changed","",changed).unwrap();
    library.publish(&id,3).unwrap();library.remove_version(&id,4,2).unwrap();
    let mut changed=graph();changed.steps.push(step(Action::Wait{milliseconds:8}));
    library.save_draft(&id,5,"New","",changed).unwrap();assert_eq!(library.publish(&id,6).unwrap(),3);
    library.delete(&id,7).unwrap();
    pinned.check().unwrap();assert_eq!(pinned.definition.steps.len(),1);
    assert_ne!(pinned.digest,graph_digest(&graph()).unwrap(),"Node identity is part of the pinned definition");
}
#[test]
fn client_supplied_snapshot_is_replaced_and_draft_runs_require_debug() {
    let mut library=Library::default();let id=library.save_draft("",0,"Flow","",graph()).unwrap();library.publish(&id,1).unwrap();
    let mut request=invocation(&id,1);request.definition=Graph::default();request.digest="forged".into();
    let actual=library.pin(request).unwrap();assert_eq!(actual.definition.steps.len(),1);actual.check().unwrap();
    assert_eq!(code(library.pin(invocation(&id,0))),"wf.version");
    let mut debug=invocation(&id,0);debug.debug=true;assert_eq!(code(library.pin(debug.clone())),"wf.changed");
    debug.draft_revision=Some(2);assert!(library.pin(debug).is_ok());
}
#[test]
fn branches_only_export_variables_defined_on_both_paths() {
    let mut g=graph();g.inputs.push(input("choose",Type::Boolean));
    let read=||step(Action::Read{selector:"h1".into(),variable:"title".into(),sensitive:false,timeout_ms:1000});
    g.steps.push(step(Action::Branch{variable:"choose".into(),equals:json!(true),yes:vec![read()],no:vec![]}));
    g.outputs=vec!["title".into()];assert_eq!(code(g.check()),"wf.output");
    if let Action::Branch{no,..}=&mut g.steps[1].action {no.push(read());}
    g.check().unwrap();
}
#[test]
fn loops_have_bounded_iteration_and_lexical_item_variables() {
    let mut g=Graph{inputs:vec![input("urls",Type::List)],..Default::default()};
    g.steps.push(step(Action::ForEach{variable:"urls".into(),item:"item".into(),steps:vec![step(Action::Navigate{url:"{{item}}".into()})]}));g.check().unwrap();
    g.steps.push(step(Action::Navigate{url:"{{item}}".into()}));assert_eq!(code(g.check()),"wf.variableMissing");
    let mut g=graph();g.steps.push(step(Action::Repeat{count:101,steps:vec![step(Action::Wait{milliseconds:1})]}));assert_eq!(code(g.check()),"wf.loop");
}
#[test]
fn secret_inputs_are_reference_only_and_cannot_reach_navigation_or_records() {
    let mut library=Library::default();let secret=library.secret_save("","Account password","PRIVATE_FIXTURE_SECRET_NEVER_LOG").unwrap();
    let mut g=graph();g.inputs.push(input("password",Type::Secret));
    g.steps.push(step(Action::Type{selector:"#password".into(),text:"{{password}}".into(),clear:true,submit:false,timeout_ms:1000}));
    let id=library.save_draft("",0,"Credentials","",g.clone()).unwrap();library.publish(&id,1).unwrap();
    let mut request=invocation(&id,1);request.bindings.insert("password".into(),json!({"secret_id":secret}));
    let pinned=library.pin(request).unwrap();let vars=library.variables(&pinned).unwrap();
    assert_eq!(render("{{password}}",&vars,true).unwrap(),"PRIVATE_FIXTURE_SECRET_NEVER_LOG");
    assert_eq!(code(render("{{password}}",&vars,false)),"wf.secretPlacement");
    assert!(!serde_json::to_string(&runner::views(&vars)).unwrap().contains("PRIVATE_FIXTURE_SECRET"));
    assert!(!serde_json::to_string(&library.secrets()).unwrap().contains("PRIVATE_FIXTURE_SECRET"));
    assert!(!serde_json::to_string(&pinned).unwrap().contains("PRIVATE_FIXTURE_SECRET"));
    g.steps[0].action=Action::Navigate{url:"https://example.invalid/?p={{password}}".into()};assert_eq!(code(g.check()),"wf.secretPlacement");
    g.inputs[1].default=Some(json!("plaintext"));assert_eq!(code(g.check()),"wf.input");
}
#[test]
fn graph_shape_rejects_duplicate_ids_and_dangerous_literal_addresses() {
    let mut g=graph();g.steps.push(g.steps[0].clone());assert_eq!(code(g.shape()),"wf.node");
    for url in ["javascript:alert(1)","file:///secret","chrome://settings","http://user:pass@example.invalid/"] {
        let mut g=graph();g.steps[0].action=Action::Navigate{url:url.into()};assert!(g.check().is_err(),"{url}");
    }
    let mut g=graph();for _ in 0..9 {g.steps=vec![step(Action::Repeat{count:1,steps:g.steps})];}assert_eq!(code(g.shape()),"wf.limit");
}
#[test]
fn type_checked_bindings_and_interpolation_preserve_data() {
    let mut g=graph();g.inputs.extend([input("count",Type::Number),input("ready",Type::Boolean),input("urls",Type::List)]);
    let mut supplied=BTreeMap::from([("url".into(),json!("https://example.invalid/")),("count".into(),json!(3)),("ready".into(),json!(true)),("urls".into(),json!(["a","b"]))]);
    g.bindings(&supplied).unwrap();supplied.insert("count".into(),json!("three"));assert_eq!(code(g.bindings(&supplied)),"wf.input");
    let vars=BTreeMap::from([("text".into(),Variable{value:json!("literal {{other}} \" </script>"),sensitive:false})]);
    assert_eq!(render("Prefix {{text}}",&vars,false).unwrap(),"Prefix literal {{other}} \" </script>");
    let vars=BTreeMap::from([("first".into(),Variable{value:json!("{{second}}"),sensitive:false}),
        ("second".into(),Variable{value:json!("actual"),sensitive:false})]);
    assert_eq!(render("{{first}} / {{second}}",&vars,false).unwrap(),"{{second}} / actual","Inserted data is not another template");
    assert_eq!(code(references("{{missing")),"wf.template");
    assert_eq!(code(references("{{__proto__}}")),"wf.template");
}
#[tokio::test]
async fn library_and_secret_roundtrip_use_real_encrypted_sqlite_and_cleanup_is_scoped() {
    let temp=crate::tmp::TempDir::new("workflow-storage");let db=temp.join("fury.db");
    let store=Store::open_for_tests(&db).await.unwrap();
    let mut library=Library::default();library.secret_save("","Password","PRIVATE_FIXTURE_SECRET_NEVER_LOG").unwrap();
    let id=library.save_draft("",0,"Encrypted workflow","",graph()).unwrap();library.publish(&id,1).unwrap();library.save(&store).await.unwrap();
    let restored=Library::load(&store).await.unwrap();assert_eq!(restored.flows[0].versions[0].digest,library.flows[0].versions[0].digest);
    assert_eq!(restored.secrets[0].value,"PRIVATE_FIXTURE_SECRET_NEVER_LOG");
    let pin=library.pin(invocation(&id,1)).unwrap();
    let reference=pin.persist(&store,uuid::Uuid::now_v7().to_string()).await.unwrap();
    reference.check().unwrap();
    let plain=serde_json::to_string(&reference).unwrap();
    assert!(!plain.contains("https://example.invalid")&&!plain.contains("{{url}}"));
    assert_eq!(reference.resolve(&store).await.unwrap().bindings["url"],json!("https://example.invalid/"));
    let keep=uuid::Uuid::now_v7().to_string();let old=uuid::Uuid::now_v7().to_string();
    for key in [format!("workflow_run:{keep}"),format!("workflow_run:{old}"),format!("workflow_image:{old}:1"),format!("workflowXrun:{old}"),"other_value".into()] {
        store.save_local_value(&key,Some(&json!("fixture"))).await.unwrap();
    }
    store.cleanup_workflow_records(&HashSet::from([keep.clone()])).await.unwrap();
    assert!(store.local_value(&format!("workflow_run:{keep}")).await.unwrap().is_some());
    assert!(store.local_value(&format!("workflow_run:{old}")).await.unwrap().is_none());
    assert!(store.local_value(&format!("workflow_image:{old}:1")).await.unwrap().is_none());
    assert!(store.local_value(&format!("workflowXrun:{old}")).await.unwrap().is_some());
    assert!(store.local_value("other_value").await.unwrap().is_some());
    store.close_for_tests().await;drop(store);
    assert!(!std::fs::read(&db).unwrap().windows(b"PRIVATE_FIXTURE_SECRET".len()).any(|v|v==b"PRIVATE_FIXTURE_SECRET"));
}

#[test]
fn script_definitions_use_the_existing_graph_and_keep_old_digests() {
    assert_eq!(serde_json::to_string(&Graph::default()).unwrap(),r#"{"inputs":[],"outputs":[],"steps":[]}"#);
    for language in ["javascript","python"] {
        let g:Graph=serde_json::from_value(json!({"inputs":[],"outputs":["result"],"steps":[],
            "script":{"language":language,"source":"main", "entrypoint":"main", "timeout_ms":1000,"use_credentials":false}})).unwrap();
        g.check().unwrap();
        let mut mixed=g.clone();mixed.steps.push(step(Action::Screenshot));
        assert_eq!(code(mixed.check()),"script.shape");
        let mut secret=g.clone();secret.inputs.push(input("password",Type::Secret));
        assert_eq!(code(secret.check()),"script.credentials");
    }
}

#[test]
fn script_trust_binds_graph_runtime_and_revision_and_is_not_client_supplied() {
    let mut library=Library::default();
    let g:Graph=serde_json::from_value(json!({"outputs":["result"],"script":{"language":"javascript","source":"async function main(c){return {result:1}}","entrypoint":"main","timeout_ms":1000}})).unwrap();
    let runtime=script::Runtime{language:script::Language::Javascript,path:"/fixture/node".into(),sha256:"a".repeat(64),version:"v24.0.0".into()};
    let id=library.save_draft("",0,"Script","",g.clone()).unwrap();library.publish(&id,1).unwrap();
    let request=Invocation{id:id.clone(),version:1,..Default::default()};
    assert_eq!(code(library.pin(request.clone())),"script.untrusted");
    assert_eq!(code(library.trust_script(&id,2,1,&"b".repeat(64),runtime.clone())),"script.untrusted");
    library.trust_script(&id,2,1,&graph_digest(&g).unwrap(),runtime.clone()).unwrap();
    let pin=library.pin(request.clone()).unwrap();library.authorize_script(&pin).unwrap();
    library.save_draft(&id,3,"Rename only","Metadata",g.clone()).unwrap();library.authorize_script(&pin).unwrap();
    let mut changed=g.clone();changed.script.as_mut().unwrap().timeout_ms=2000;
    library.save_draft(&id,4,"Changed capability","",changed).unwrap();
    assert_eq!(code(library.authorize_script(&pin)),"script.untrusted");
    library.trust_script(&id,5,1,&graph_digest(&g).unwrap(),runtime).unwrap();
    assert_eq!(code(library.authorize_script(&pin)),"script.untrusted","Explicit re-trust never revives an old scheduled claim");
    let pin=library.pin(request).unwrap();library.revoke_script(&id,6).unwrap();
    assert_eq!(code(library.authorize_script(&pin)),"script.untrusted");
}
#[tokio::test]
async fn script_wire_has_bounded_frames_and_rejects_partial_records() {
    use tokio::io::BufReader;
    for data in [b"12345\n".as_slice(),b"partial".as_slice()] {
        assert!(script::worker::Reader::new(BufReader::new(data),5).packet().await.is_err());
    }
    assert_eq!(script::worker::Reader::new(BufReader::new(b"{}\n".as_slice()),5).packet().await.unwrap().unwrap(),b"{}\n");
    let temp=crate::tmp::TempDir::new("script-runtime");let path=temp.join("node");std::fs::write(&path,b"fixture interpreter").unwrap();
    let runtime=script::Runtime{language:script::Language::Javascript,path:path.canonicalize().unwrap().to_string_lossy().into(),sha256:"a".repeat(64),version:"v24.0.0".into()};
    assert_eq!(code(runtime.verify().await),"script.runtimeChanged");
}

#[tokio::test]
async fn script_frames_survive_select_cancellation_between_chunks() {
    use tokio::io::{AsyncWriteExt,BufReader};
    let (mut write,read)=tokio::io::duplex(32);
    let producer=tokio::spawn(async move {
        write.write_all(b"first ").await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        write.write_all(b"second\n").await.unwrap();
    });
    let mut reader=script::worker::Reader::new(BufReader::new(read),64);
    assert!(tokio::time::timeout(std::time::Duration::from_millis(10),reader.packet()).await.is_err());
    assert_eq!(reader.packet().await.unwrap().unwrap(),b"first second\n");producer.await.unwrap();
}

#[tokio::test(start_paused=true)]
async fn script_pipe_writes_are_bounded_even_when_the_receiver_never_reads() {
    let (mut writer,_reader)=tokio::io::duplex(1);
    assert_eq!(code(script::worker::send(&mut writer,&json!({"reply":"x".repeat(4096)})).await),"wf.timeout");
}

#[test]
fn script_files_import_as_new_untrusted_drafts_and_export_only_portable_content() {
    for (file,language) in [("Example.js",script::Language::Javascript),("Example.py",script::Language::Python)] {
        let imported=exchange::import(file,"main source".as_bytes()).unwrap();
        assert_eq!(imported.graph.script.as_ref().unwrap().language,language);
        assert_eq!(imported.graph.script.as_ref().unwrap().source,"main source");
        assert!(!imported.graph.script.as_ref().unwrap().use_credentials);
        assert!(exchange::import("outside.exe",b"data").is_err());
    }
    let mut library=Library::default();let id=library.save_draft("",0,"Portable","Notes",graph()).unwrap();
    let exported=exchange::export(&library.flows[0],"json").unwrap();
    let value:Value=serde_json::from_str(&exported).unwrap();
    for key in ["id","versions","script_trust","bindings","trust_revision"] {assert!(value.get(key).is_none());}
    let imported=exchange::import("flow.json",exported.as_bytes()).unwrap();assert_eq!(imported.name,"Portable");
    assert_eq!(graph_digest(&imported.graph).unwrap(),graph_digest(&library.flows[0].draft).unwrap());
    let mut forged=value.clone();forged["script_trust"]=json!({"runtime":{"path":"PRIVATE_MACHINE_PATH"}});
    assert!(exchange::import("flow.json",serde_json::to_string(&forged).unwrap().as_bytes()).is_err());
    assert_eq!(code(library.pin(invocation(&id,9))),"wf.version");
}

#[test]
fn portable_files_reject_bad_encodings_limits_paths_and_embedded_local_authority() {
    for (name,bytes) in [("x.js",vec![0xff]),("x.py",Vec::new()),("../x.py",b"main".to_vec()),("x.js",vec![b'x';96*1024+1])] {
        assert!(exchange::import(name,&bytes).is_err());
    }
    let g:Graph=serde_json::from_value(json!({"script":{"language":"python","source":"main","entrypoint":"main","timeout_ms":1000,"use_credentials":true}})).unwrap();
    let portable=exchange::Portable{format:"fury.workflow".into(),version:1,name:"Portable".into(),notes:String::new(),graph:g};
    let bytes=serde_json::to_vec(&portable).unwrap();
    assert!(!exchange::import("copy.json",&bytes).unwrap().graph.script.unwrap().use_credentials);
    let mut value=serde_json::to_value(portable).unwrap();value["version"]=json!(2);
    assert_eq!(code(exchange::import("copy.json",&serde_json::to_vec(&value).unwrap())),"wf.fileVersion");
    value["version"]=json!(1);value["graph"]["bindings"]=json!({"password":"PRIVATE_BINDING"});
    assert_eq!(code(exchange::import("copy.json",&serde_json::to_vec(&value).unwrap())),"wf.fileInvalid");
}
