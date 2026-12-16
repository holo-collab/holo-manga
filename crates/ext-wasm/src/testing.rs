//! For tests here and in the app: small JavaScript modules that speak the command protocol
//! through `holoHost`. Commands ending in `!` throw, `~` spin forever, `+` grow memory until OOM,
//! and `@` loop HTTP requests until one fails. Failed HTTP requests return [OFFLINE].

pub const OFFLINE: &str = "ERROR java.io.IOException: offline";

/// A fake JS extension module. If `initial_mb > 0`, allocates that many megabytes at startup.
pub fn fake_module_js(initial_mb: u32) -> String {
    format!(
        r#"function holoMain() {{
  var held = [];
  if ({initial_mb} > 0) {{
    held.push(new Uint8Array({initial_mb} * 1024 * 1024));
  }}
  while (true) {{
    var n = holoHost.nextCmd();
    if (n < 0) break;
    var cmd = holoHost.takeText(n);
    if (cmd === undefined) break;
    var last = cmd.length > 0 ? cmd.charAt(cmd.length - 1) : "";
    if (last === "!") {{
      throw new Error("unreachable");
    }}
    if (last === "~") {{
      while (true) {{}}
    }}
    if (last === "@") {{
      while (holoHost.http("GET\nfake://" + cmd + "\n0\n0\n") >= 0) {{}}
    }}
    if (last === "+") {{
      while (true) {{
        held.push(new Uint8Array(1024 * 1024));
      }}
    }}
    var rlen = holoHost.http("GET\nfake://" + cmd + "\n0\n0\n");
    if (rlen < 0) {{
      holoHost.result({offline:?});
    }} else {{
      var buf = new Uint8Array(rlen);
      holoHost.take(buf, rlen);
      var i = 0;
      var nl = 0;
      while (i < rlen && nl < 5) {{
        if (buf[i] === 10) nl++;
        i++;
      }}
      holoHost.result(buf.subarray(i, rlen), rlen - i);
    }}
  }}
}}
"#,
        offline = OFFLINE
    )
}

/// A JS module that hands every command to `holoHost.jsEval` and answers `OK\n<json>`.
pub fn js_module_js() -> &'static str {
    r#"function holoMain() {
  while (true) {
    var n = holoHost.nextCmd();
    if (n < 0) break;
    var req = new Uint8Array(n);
    if (!holoHost.take(req, n)) break;
    var rlen = holoHost.jsEval(req, n);
    if (rlen < 0) {
      holoHost.result("ERROR jsEval failed\n");
      continue;
    }
    var resp = new Uint8Array(rlen);
    holoHost.take(resp, rlen);
    var out = new Uint8Array(3 + rlen);
    out[0] = 79; out[1] = 75; out[2] = 10;
    out.set(resp, 3);
    holoHost.result(out, out.byteLength);
  }
}
"#
}
