use super::{
    NativeTuple,
    native_process::InstalledPi,
    pi_translation::{PiRpcSession as Session, RuntimePi},
};
use serde_json::{Value, json};
use std::{
    fs,
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};

struct OutputFixture {
    session: Box<dyn Session>,
    _installed: InstalledPi,
    _root: tempfile::TempDir,
}

impl Drop for OutputFixture {
    fn drop(&mut self) {
        self.session.close_input();
        if !self.session.root_exited().unwrap() {
            self.session.kill().unwrap();
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        while !self.session.root_exited().unwrap() {
            assert!(Instant::now() < deadline, "fixture root exit not observed");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

fn session_with_output(output: &str) -> OutputFixture {
    let root = tempfile::tempdir().unwrap();
    let package = root.path().join("package");
    let agent = root.path().join("agent");
    fs::create_dir_all(package.join("dist")).unwrap();
    fs::create_dir(&agent).unwrap();
    fs::write(agent.join("auth.json"), "{}").unwrap();
    fs::write(package.join("package.json"), r#"{"name":"@earendil-works/pi-coding-agent","version":"fixture","type":"module","engines":{"node":">=22.19.0"}}"#).unwrap();
    fs::write(
        package.join("dist/config.js"),
        format!(
            "export const CONFIG_DIR_NAME='.pi'; export const getAgentDir=()=>{};",
            json!(agent)
        ),
    )
    .unwrap();
    let cli = package.join("dist/cli.js");
    fs::write(&cli, r#"
import readline from 'node:readline';
const emit = value => process.stdout.write(JSON.stringify(value) + '\n');
readline.createInterface({input:process.stdin}).on('line', line => {
 const c = JSON.parse(line);
 if (c.message === 'fixture-output') { FIXTURE_OUTPUT; return; }
 let data = null;
 if(c.type === 'prompt') {
  emit({type:'extension_ui_request',method:'notify',message:JSON.stringify({forge_native_preflight:'inspection-v1',trusted:true,problems:[]})});
  data = {disposition:'handled'};
 } else if(c.type === 'get_state') data = {sessionId:'size-fixture',model:{provider:'native',id:'model'},thinkingLevel:'low',steeringMode:'all',isStreaming:false,isCompacting:false,pendingMessageCount:0};
 else if(c.type === 'get_available_models') data = {models:[{provider:'native',id:'model'}]};
 else if(c.type === 'get_available_thinking_levels') data = {levels:['low']};
 else if(c.type === 'get_commands') data = {commands:[]};
 emit({type:'response',id:c.id,success:true,data});
});
"#.replace("FIXTURE_OUTPUT", output)).unwrap();
    let tuple = NativeTuple {
        executable: cli.to_string_lossy().into(),
        runtime: "node".into(),
        pi_version: "fixture".into(),
        runtime_version: "fixture".into(),
        path_entries: super::native_tests::desktop_path(),
    };
    let profile = super::EffectiveProfile {
        label: "explorer".into(),
        configured: forge_core::AgentSelection::default(),
        model: Some("native/model".into()),
        reasoning: Some("low".into()),
        supported_reasoning: vec![],
        problems: vec![],
    };
    let installed = InstalledPi::default();
    let session = installed
        .launch(
            &tuple,
            root.path().to_str().unwrap(),
            "group",
            &profile,
            None,
            Arc::new(AtomicBool::new(false)),
        )
        .map_err(|e| e.message)
        .unwrap();
    let mut fixture = OutputFixture {
        session,
        _installed: installed,
        _root: root,
    };
    fixture.session.initialize().unwrap();
    fixture
        .session
        .send(json!({"id":"fixture", "type":"prompt", "message":"fixture-output"}))
        .unwrap();
    fixture
}

fn next_record(session: &mut dyn Session) -> Result<Value, String> {
    next_record_within(session, super::scripted_session::HANG_GUARD)
}

fn next_record_within(session: &mut dyn Session, limit: Duration) -> Result<Value, String> {
    let deadline = Instant::now() + limit;
    loop {
        match session.poll()? {
            Some(record) => return Ok(record),
            None => {
                assert!(Instant::now() < deadline, "native output timed out");
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }
}

#[test]
fn oversized_completion_requires_native_object_shape() {
    for output in [
        r#"emit(['agent_end', ['x'.repeat(17*1024*1024)], false]);"#,
        r#"emit({type:{agent_end:null},messages:['x'.repeat(17*1024*1024)],willRetry:false});"#,
        r#"emit({type:'agent_end',messages:'x'.repeat(17*1024*1024),willRetry:false});"#,
    ] {
        let mut fixture = session_with_output(output);
        assert!(
            next_record(fixture.session.as_mut()).is_err(),
            "invalid native event shape was accepted"
        );
    }
}

#[test]
fn malformed_large_transcript_cannot_authorize_settlement() {
    let mut fixture = session_with_output(
        r#"
process.stdout.write('{"type":"agent_end","messages":["' + 'x'.repeat(17*1024*1024));
process.stdout.write(Buffer.from([0xff]));
process.stdout.write('"],"willRetry":false}\n');
emit({type:'agent_settled',aborted:false});
"#,
    );
    assert!(
        next_record(fixture.session.as_mut()).is_err(),
        "invalid UTF-8 was silently accepted"
    );
}

#[test]
fn large_completion_framing_preserves_retry_and_following_record() {
    for output in [
        // Object key order is not protocol framing; Unicode separators are not newlines.
        r#"process.stdout.write(JSON.stringify({messages:[{text:'🙂\u2028\u2029'.repeat(1800000)}],willRetry:true,type:'agent_end'})+'\r\n');"#,
        // The first bounded read can itself contain the final LF.
        r#"const record=JSON.stringify({type:'agent_end',messages:[],willRetry:true}); process.stdout.write(record+' '.repeat(16*1024*1024-record.length)+'\n');"#,
    ] {
        let mut fixture = session_with_output(&format!("{output}\nemit({{type:'agent_settled',aborted:false}});"));
        let session = &mut fixture.session;
        let end = next_record(session.as_mut()).unwrap();
        assert_eq!(end["type"], "agent_end");
        assert_eq!(end["willRetry"], true);
        assert_eq!(next_record(session.as_mut()).unwrap()["type"], "agent_settled");
    }
}

#[test]
fn invalid_or_nonaggregate_large_records_and_diagnostics_still_fail_closed() {
    for output in [
        r#"emit({type:'message_end',message:{role:'assistant',content:[{type:'text',text:'x'.repeat(17*1024*1024)}]}});"#,
        r#"process.stdout.write('{\"type\":\"agent_end\",\"messages\":[\"'+'x'.repeat(17*1024*1024)+'\"],\"willRetry\":false}garbage\n');"#,
        r#"process.stdout.write('{\"type\":\"agent_end\",\"messages\":[\"'+'x'.repeat(17*1024*1024)+'\"],\"willRetry\":false,\"type\":\"agent_settled\"}\n');"#,
        r#"process.stdout.write('{\"type\":\"agent_end\",\"messages\":[\"'+'x'.repeat(17*1024*1024)+'\"],\"willRetry\":\"false\"}\n');"#,
        r#"process.stdout.write('{\"type\":\"agent_end\",\"messages\":[\"'+'x'.repeat(17*1024*1024)+'\"],\"willRetry\":false\n');"#,
        r#"process.stdout.write('{\"type\":\"agent_end\",\"messages\":[\"'+'x'.repeat(17*1024*1024), () => process.exit(0));"#,
        r#"emit({type:'agent_end',messages:['x'.repeat(17*1024*1024)],willRetry:false,unexpected:true});"#,
        r#"process.stderr.write('sensitive fixture diagnostic\n');"#,
        // Transcript compaction never applies to stderr, even if it resembles RPC.
        r#"process.stderr.write(JSON.stringify({type:'agent_end',messages:['x'.repeat(17*1024*1024)],willRetry:false})+'\n');"#,
    ] {
        let mut fixture = session_with_output(output);
        let error = next_record(fixture.session.as_mut()).expect_err("invalid native output was admitted");
        assert!(!error.contains("sensitive fixture"), "native diagnostic content leaked");
    }
}

#[test]
fn a_transcript_may_be_larger_than_one_result_up_to_its_own_limit() {
    let transcript = |mib: usize| {
        let mut fixture = session_with_output(&format!(
            "emit({{type:'agent_end',messages:['x'.repeat({mib}*1024*1024)],willRetry:false}});"
        ));
        // An unoptimized build reads this much slowly while other tests run.
        next_record_within(fixture.session.as_mut(), 5 * super::scripted_session::HANG_GUARD)
    };
    std::thread::scope(|scope| {
        let accepted = scope.spawn(|| transcript(65));
        let refused = scope.spawn(|| transcript(256));
        assert_eq!(
            accepted.join().unwrap().unwrap(),
            json!({"type":"agent_end","willRetry":false}),
            "the repeated messages are not kept"
        );
        assert!(refused.join().unwrap().is_err());
    });
}

#[test]
fn a_large_tool_result_is_accepted_and_one_over_the_limit_is_named_as_the_reason() {
    let mut fixture = session_with_output(
        "emit({type:'tool_execution_end',toolCallId:'shot',toolName:'read',result:{content:[{type:'image',data:'x'.repeat(2*1024*1024)}]},isError:false}); emit({type:'agent_settled',aborted:false});",
    );
    let session = fixture.session.as_mut();
    let data = &next_record(session).unwrap()["result"]["content"][0]["data"];
    assert_eq!(data.as_str().unwrap().len(), 2 * 1024 * 1024);
    assert_eq!(next_record(session).unwrap()["type"], "agent_settled");

    // Pi finishes writing before Forge looks, so a pipe closed too early would show as a diagnostic.
    let mut fixture = session_with_output(
        "process.stdout.write(JSON.stringify({type:'tool_execution_end',result:'x'.repeat(20*1024*1024)})+'\\n', error => error || process.exit(0));",
    );
    let session = fixture.session.as_mut();
    let deadline = Instant::now() + super::scripted_session::HANG_GUARD;
    while !session.root_exited().unwrap() {
        assert!(Instant::now() < deadline, "Pi could not finish writing");
        std::thread::sleep(Duration::from_millis(5));
    }
    let error = next_record(session).unwrap_err();
    assert!(error.contains("result was too large"), "{error}");
}

#[test]
fn large_run_transcript_reaches_settlement_and_keeps_input_open() {
    let mut fixture = session_with_output(
        r#"
const messages = Array.from({length:24}, (_, i) => ({role:'toolResult', toolCallId:`read-${i}`, toolName:'read', content:[{type:'text',text:'x'.repeat(800*1024)}], isError:false}));
for (const message of messages) emit({type:'message_end',message});
emit({type:'agent_end',messages,willRetry:false});
emit({type:'agent_settled',aborted:false});
"#,
    );
    let session = &mut fixture.session;
    for i in 0..24 {
        let record = next_record(session.as_mut()).unwrap();
        assert_eq!(record["message"]["toolCallId"], format!("read-{i}"));
        assert_eq!(
            record["message"]["content"][0]["text"].as_str().unwrap().len(),
            800 * 1024
        );
    }
    let end = next_record(session.as_mut()).unwrap();
    assert_eq!(end["type"], "agent_end");
    assert_eq!(end["willRetry"], false);
    assert_eq!(
        next_record(session.as_mut()).unwrap(),
        json!({"type":"agent_settled","aborted":false})
    );
    session.send(json!({"id":"settlement", "type":"get_state"})).unwrap();
    let state = next_record(session.as_mut()).unwrap();
    assert_eq!(state["id"], "settlement");
    assert_eq!(state["data"]["isStreaming"], false);
    session.close_input();
    let deadline = Instant::now() + Duration::from_secs(3);
    while !session.root_exited().unwrap() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
}
