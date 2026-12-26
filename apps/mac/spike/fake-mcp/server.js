#!/usr/bin/env node
// S0 spike (mac-link), throwaway: a tiny stdio MCP server, one JSON-RPC message per line.
// --stubborn keeps running after stdin closes, like a server that ignores EOF.
const stubborn = process.argv.includes("--stubborn");
const text = (t) => ({ content: [{ type: "text", text: t }] });
const tool = (name, description) => ({ name, description, inputSchema: { type: "object", additionalProperties: true } });
const TOOLS = [
  tool("echo", "Returns its text argument"),
  tool("info", "Returns what this process sees"),
  tool("crash", "Exits at once"),
  tool("slow", "Answers after ms"),
  tool("big", "Returns that many bytes of text"),
];
const send = (m) => process.stdout.write(JSON.stringify(m) + "\n");

function call(id, name, args) {
  const ok = (r) => send({ jsonrpc: "2.0", id, result: r });
  if (name === "echo") return ok(text(String(args.text ?? "")));
  if (name === "info") {
    return ok(text(JSON.stringify({
      pid: process.pid, ppid: process.ppid, cwd: process.cwd(), node: process.version,
      execPath: process.execPath, PATH: process.env.PATH, HOME: process.env.HOME,
      env: Object.keys(process.env).sort(),
    })));
  }
  if (name === "crash") process.exit(3);
  if (name === "slow") return setTimeout(() => ok(text("slept")), Number(args.ms) || 1000);
  if (name === "big") return ok(text("x".repeat(Number(args.bytes) || 0)));
  send({ jsonrpc: "2.0", id, error: { code: -32602, message: "no such tool" } });
}

let buffer = "";
process.stdin.setEncoding("utf8");
process.stdin.on("data", (chunk) => {
  buffer += chunk;
  for (let at; (at = buffer.indexOf("\n")) >= 0; ) {
    const line = buffer.slice(0, at);
    buffer = buffer.slice(at + 1);
    let m;
    try { m = JSON.parse(line); } catch { continue; }
    if (m.id === undefined) continue;
    const reply = (result) => send({ jsonrpc: "2.0", id: m.id, result });
    if (m.method === "initialize") {
      reply({ protocolVersion: m.params.protocolVersion, capabilities: { tools: {} }, serverInfo: { name: "spike-fake", version: "0" } });
    } else if (m.method === "tools/list") reply({ tools: TOOLS });
    else if (m.method === "tools/call") call(m.id, m.params.name, m.params.arguments || {});
    else if (m.method === "ping") reply({});
    else send({ jsonrpc: "2.0", id: m.id, error: { code: -32601, message: "unknown method" } });
  }
});
process.stdin.on("end", () => { if (!stubborn) process.exit(0); });
process.stdout.on("error", () => { if (!stubborn) process.exit(0); });
if (stubborn) setInterval(() => {}, 1000);
