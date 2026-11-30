use this_module_sdk::{
    Effect, Entity, Field, Level, Manifest, Module, Op, OperationDecl, Request, Response, Value,
    json, rt, serde_json,
};

const VERSION: &str = env!("THIS_STANDALONE_GUEST_VERSION");
struct Standalone;

impl Module for Standalone {
    fn manifest() -> Manifest {
        let manifest = Manifest::new("standalone", VERSION)
            .operation(OperationDecl::new("ping", "Ping"))
            .operation_policy("standalone.ping", "role:operator")
            .operation(OperationDecl::new("disabled", "Disabled"));
        if VERSION == "0.3.0" {
            manifest.entity(
                Entity::new("note", "notes")
                    .field(Field::string("message"))
                    .permission("list", "authenticated")
                    .permission("get", "authenticated")
                    .permission("create", "authenticated")
                    .permission("update", "authenticated")
                    .permission("delete", "authenticated"),
            )
        } else {
            manifest
        }
    }

    fn handle(req: Request) -> Response {
        // The guest can answer arbitrary names, so the host must enforce declaration.
        if req.op != Op::Call {
            return Response::ok(Value::Null);
        }
        let response = Response::ok(json!({
            "version": VERSION,
            "name": req.name,
            "entity": req.entity,
            "rows": req.rows,
            "input": req.input,
        }))
        .effect(Effect::emit("processed", json!({"version": VERSION})))
        .effect(Effect::log(Level::Info, "processed"));

        match req.input.get("effect").and_then(Value::as_str) {
            Some("foreign") => {
                response.effect(Effect::put("foreign_row", json!({"message": "invalid"})))
            }
            Some("put") => response.effect(Effect::put("note", json!({"message": "changed"}))),
            Some("delete") => response.effect(Effect::delete(
                "note",
                req.input["id"]
                    .as_str()
                    .expect("the test supplies a row ID"),
            )),
            _ => response,
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn alloc(len: i32) -> i32 {
    rt::alloc(len)
}

#[unsafe(no_mangle)]
pub extern "C" fn manifest() -> i64 {
    rt::manifest::<Standalone>()
}

#[unsafe(no_mangle)]
pub extern "C" fn handle(op_ptr: i32, op_len: i32, req_ptr: i32, req_len: i32) -> i64 {
    // The harness allocated and filled this region through `alloc`.
    let request =
        unsafe { std::slice::from_raw_parts(req_ptr as usize as *const u8, req_len as usize) };
    let request: Value = serde_json::from_slice(request).expect("valid request");
    // The SDK maps both missing and null to None. Check the actual bytes to distinguish them.
    if request["op"] == "call" {
        assert_eq!(request.get("entity"), Some(&Value::Null));
        assert_eq!(request.get("rows"), Some(&json!([])));
    }
    rt::handle::<Standalone>(op_ptr, op_len, req_ptr, req_len)
}
