#!/usr/bin/env node
/**
 * Zero-dependency Node.js (v24+) rule.v1 validator CLI.
 * Mirrors the exact checks of the Rust `rule-validator` crate so rules can be
 * validated immediately even in environments without a Rust toolchain.
 *
 * Usage:
 *   node rules/validator/validate.mjs check [--schema ...] [--games-dir ...]
 *   node rules/validator/validate.mjs bundle [--out rules/rules-bundle.json]
 */

import fs from "node:fs";
import path from "node:path";

/** Minimal TOML parser supporting sections, [[array_tables]], strings, ints, bools, string arrays. */
function parseToml(text) {
  const root = {};
  let current = root;
  const lines = text.split(/\r?\n/);

  function setPath(obj, parts, isArrayTable) {
    let cur = obj;
    for (let i = 0; i < parts.length - 1; i++) {
      const k = parts[i];
      if (!(k in cur)) cur[k] = {};
      cur = Array.isArray(cur[k]) ? cur[k][cur[k].length - 1] : cur[k];
    }
    const last = parts[parts.length - 1];
    if (isArrayTable) {
      if (!Array.isArray(cur[last])) cur[last] = [];
      const elem = {};
      cur[last].push(elem);
      return elem;
    }
    if (!(last in cur)) cur[last] = {};
    return cur[last];
  }

  function stripComment(str) {
    let inSingle = false;
    let inDouble = false;
    let esc = false;
    for (let i = 0; i < str.length; i++) {
      const ch = str[i];
      if (esc) {
        esc = false;
        continue;
      }
      if (inDouble && ch === "\\") {
        esc = true;
        continue;
      }
      if (!inDouble && ch === "'") inSingle = !inSingle;
      else if (!inSingle && ch === '"') inDouble = !inDouble;
      else if (!inSingle && !inDouble && ch === "#") return str.slice(0, i).trim();
    }
    return str.trim();
  }

  function parseValue(raw) {
    const s = raw.trim();
    if (s === "true") return true;
    if (s === "false") return false;
    if (/^-?\d+$/.test(s)) return Number.parseInt(s, 10);
    if (s.startsWith('"') && s.endsWith('"')) return JSON.parse(s);
    if (s.startsWith("'") && s.endsWith("'")) return s.slice(1, -1);
    if (s.startsWith("[") && s.endsWith("]")) {
      const inner = s.slice(1, -1).trim();
      if (!inner) return [];
      const items = [];
      let buf = "";
      let inS = false;
      let inD = false;
      let esc = false;
      for (let i = 0; i < inner.length; i++) {
        const c = inner[i];
        if (esc) {
          buf += c;
          esc = false;
          continue;
        }
        if (inD && c === "\\") {
          buf += c;
          esc = true;
          continue;
        }
        if (!inD && c === "'") inS = !inS;
        else if (!inS && c === '"') inD = !inD;
        if (!inS && !inD && c === ",") {
          if (buf.trim()) items.push(parseValue(buf));
          buf = "";
        } else {
          buf += c;
        }
      }
      if (buf.trim()) items.push(parseValue(buf));
      return items;
    }
    throw new Error(`Unsupported TOML value: ${s}`);
  }

  for (let i = 0; i < lines.length; i++) {
    let line = stripComment(lines[i]);
    if (!line) continue;

    if (line.startsWith("[[") && line.endsWith("]]")) {
      const parts = line.slice(2, -2).trim().split(".");
      current = setPath(root, parts, true);
      continue;
    }
    if (line.startsWith("[") && line.endsWith("]")) {
      const parts = line.slice(1, -1).trim().split(".");
      current = setPath(root, parts, false);
      continue;
    }

    const eqIdx = line.indexOf("=");
    if (eqIdx === -1) throw new Error(`Invalid TOML line ${i + 1}: ${line}`);
    const key = line.slice(0, eqIdx).trim();
    let valStr = line.slice(eqIdx + 1).trim();

    // Handle multi-line arrays
    if (valStr.startsWith("[") && !valStr.endsWith("]")) {
      while (i + 1 < lines.length) {
        i++;
        const nextLine = stripComment(lines[i]);
        valStr += " " + nextLine;
        if (nextLine.endsWith("]")) break;
      }
    }

    current[key] = parseValue(valStr);
  }
  return root;
}

/** Validate a value against a JSON Schema subset used by rule.v1.schema.json */
function validateSchema(val, schema, pathStr, errors) {
  if (schema.type === "object") {
    if (typeof val !== "object" || val === null || Array.isArray(val)) {
      errors.push(`schema error at ${pathStr}: expected object`);
      return;
    }
    for (const req of schema.required || []) {
      if (!(req in val)) errors.push(`schema error at ${pathStr}: missing required field '${req}'`);
    }
    for (const [k, v] of Object.entries(val)) {
      if (schema.properties && k in schema.properties) {
        validateSchema(v, schema.properties[k], `${pathStr}/${k}`, errors);
      } else if (schema.additionalProperties === false) {
        errors.push(`schema error at ${pathStr}/${k}: additional property not allowed`);
      }
    }
  } else if (schema.type === "array") {
    if (!Array.isArray(val)) {
      errors.push(`schema error at ${pathStr}: expected array`);
      return;
    }
    if (schema.minItems !== undefined && val.length < schema.minItems) {
      errors.push(`schema error at ${pathStr}: expected at least ${schema.minItems} item(s)`);
    }
    if (schema.uniqueItems) {
      const seen = new Set(val.map((x) => JSON.stringify(x)));
      if (seen.size !== val.length) errors.push(`schema error at ${pathStr}: duplicate items not allowed`);
    }
    if (schema.items) {
      val.forEach((item, idx) => validateSchema(item, schema.items, `${pathStr}/${idx}`, errors));
    }
  } else if (schema.type === "integer") {
    if (!Number.isInteger(val)) errors.push(`schema error at ${pathStr}: expected integer`);
    if (schema.const !== undefined && val !== schema.const) errors.push(`schema error at ${pathStr}: expected ${schema.const}`);
    if (schema.minimum !== undefined && val < schema.minimum) errors.push(`schema error at ${pathStr}: minimum is ${schema.minimum}`);
    if (schema.maximum !== undefined && val > schema.maximum) errors.push(`schema error at ${pathStr}: maximum is ${schema.maximum}`);
  } else if (schema.type === "boolean") {
    if (typeof val !== "boolean") errors.push(`schema error at ${pathStr}: expected boolean`);
  } else if (schema.type === "string") {
    if (typeof val !== "string") {
      errors.push(`schema error at ${pathStr}: expected string`);
      return;
    }
    if (schema.minLength !== undefined && val.length < schema.minLength) {
      errors.push(`schema error at ${pathStr}: string too short`);
    }
    if (schema.enum && !schema.enum.includes(val)) {
      errors.push(`schema error at ${pathStr}: '${val}' not in [${schema.enum.join(", ")}]`);
    }
    if (schema.pattern && !new RegExp(schema.pattern).test(val)) {
      errors.push(`schema error at ${pathStr}: '${val}' does not match /${schema.pattern}/`);
    }
  }
}

function runSemanticChecks(filePath, data, errors) {
  const appid = data?.meta?.appid;
  const slug = data?.meta?.slug;
  if (appid && slug) {
    const expected = `${appid}-${slug}.toml`;
    const actual = path.basename(filePath);
    if (actual !== expected) {
      errors.push(`filename mismatch: expected '${expected}', got '${actual}'`);
    }
  }

  const ac = data?.classification?.anti_cheat || "none";
  const policy = data?.classification?.anti_cheat_policy || "";
  if (["vac", "eac", "battleye"].includes(ac) && policy === "no_modification") {
    errors.push(`anti-cheat policy: anti_cheat='${ac}' must use strict_no_injection_no_divert or official_only`);
  }
  if (policy === "official_only") {
    const tierNow = data?.classification?.support_tier || "";
    const supNow = data?.channels?.supported || [];
    if (tierNow !== "official_only" || supNow.some((c) => c !== "official_fallback")) {
      errors.push(`anti-cheat official_only policy: must set support_tier='official_only' and channels.supported=['official_fallback']`);
    }
  }

  const protocols = data?.network?.protocols || [];
  const frpModes = data?.channels?.frp_modes || [];
  if (frpModes.includes("xtcp") && !protocols.includes("tcp")) {
    errors.push("frp protocol mismatch: 'xtcp' only supports TCP");
  }

  const supported = new Set(data?.channels?.supported || []);
  for (const ch of data?.channels?.recommended_order || []) {
    if (!supported.has(ch)) {
      errors.push(`channels mismatch: recommended_order item '${ch}' not in supported`);
    }
  }

  const mpMode = data?.classification?.multiplayer_mode || "";
  const tier = data?.classification?.support_tier || "";
  if (["steam_p2p_only", "official_server_only"].includes(mpMode)) {
    const nonOfficial = [...supported].filter((c) => c !== "official_fallback");
    if (nonOfficial.length > 0) {
      errors.push(
        `honest-channel check: multiplayer_mode='${mpMode}' cannot advertise custom channels [${nonOfficial.join(", ")}]`
      );
    }
  }
  if (mpMode === "steam_p2p_hijack_experimental" || supported.has("p2p_vlan_hijack")) {
    if (ac !== "none") {
      errors.push(
        `anti-cheat redline: p2p_vlan_hijack / steam_p2p_hijack_experimental is forbidden for anti_cheat='${ac}'`
      );
    }
    if (mpMode === "steam_p2p_hijack_experimental" && tier !== "partial") {
      errors.push(
        `honest-tier check: steam_p2p_hijack_experimental must use support_tier='partial', got '${tier}'`
      );
    }
    const invalidForHijack = [...supported].filter(
      (c) => !["p2p_vlan_hijack", "vlan_easytier", "vlan_wireguard", "official_fallback"].includes(c)
    );
    if (mpMode === "steam_p2p_hijack_experimental" && invalidForHijack.length > 0) {
      errors.push(
        `honest-channel check: steam_p2p_hijack_experimental cannot advertise port-forwarding channels [${invalidForHijack.join(", ")}]`
      );
    }
  }

  const mockVars = {
    "endpoint.host": "127.0.0.1",
    "endpoint.port": "27015",
    "server.password": "TestPass123",
    "server.name": "TestRoom",
    "server.max_players": "4",
    "server.port": "27015",
    "server.query_port": "27016",
    cluster_name: "Cluster_1",
  };

  const templates = [
    ["deployment.start_template", data?.deployment?.start_template],
    ["deployment.save_dir_template", data?.deployment?.save_dir_template],
    ["join_experience.uri_template", data?.join_experience?.uri_template],
    ["join_experience.launch_args_template", data?.join_experience?.launch_args_template],
    ["join_experience.console_command_template", data?.join_experience?.console_command_template],
  ];

  for (const [label, tpl] of templates) {
    if (typeof tpl !== "string") continue;
    const lower = tpl.toLowerCase();
    for (const pat of ["| iex", "invoke-expression", "; rm -rf", "&& rm ", "powershell -enc"]) {
      if (lower.includes(pat)) errors.push(`security: ${label} contains forbidden pattern '${pat}'`);
    }
    if (["vac", "eac", "battleye"].includes(ac)) {
      for (const pat of ["windivert", "inject", "dll", "hook", "modify_files", "cheat"]) {
        if (lower.includes(pat)) errors.push(`anti-cheat redline: ${label} references '${pat}'`);
      }
    }
    let rendered = tpl;
    for (const [k, v] of Object.entries(mockVars)) {
      rendered = rendered.replaceAll(`{{${k}}}`, v);
    }
    const leftover = rendered.match(/\{\{[^}]+\}\}/g);
    if (leftover) {
      errors.push(`template smoke test failed in ${label}: unresolved ${leftover.join(", ")}`);
    }
  }
}

function main() {
  const args = process.argv.slice(2);
  const cmd = args[0] || "check";
  const getArg = (flag, fallback) => {
    const idx = args.indexOf(flag);
    return idx !== -1 && args[idx + 1] ? args[idx + 1] : fallback;
  };

  const schemaPath = getArg("--schema", "rules/schema/rule.v1.schema.json");
  const gamesDir = getArg("--games-dir", "rules/games");
  const outPath = getArg("--out", "rules/rules-bundle.json");

  const schema = JSON.parse(fs.readFileSync(schemaPath, "utf8"));
  const files = fs
    .readdirSync(gamesDir)
    .filter((f) => f.endsWith(".toml"))
    .sort()
    .map((f) => path.join(gamesDir, f));

  if (files.length === 0) {
    console.error(`No .toml files found in ${gamesDir}`);
    process.exit(1);
  }

  const seenAppIds = new Set();
  const bundled = [];
  let hasError = false;

  for (const file of files) {
    const errors = [];
    let parsed = null;
    try {
      parsed = parseToml(fs.readFileSync(file, "utf8"));
      validateSchema(parsed, schema, "", errors);
      runSemanticChecks(file, parsed, errors);
      const id = parsed?.meta?.appid;
      if (id !== undefined) {
        if (seenAppIds.has(id)) errors.push(`duplicate appid ${id}`);
        seenAppIds.add(id);
      }
    } catch (e) {
      errors.push(`parse error: ${e.message}`);
    }

    if (errors.length === 0) {
      console.log(`[PASS] ${file} (appid=${parsed.meta.appid}, slug=${parsed.meta.slug})`);
      bundled.push(parsed);
    } else {
      hasError = true;
      console.error(`[FAIL] ${file}`);
      for (const err of errors) console.error(`  - ${err}`);
    }
  }

  if (hasError) process.exit(1);

  if (cmd === "bundle") {
    fs.writeFileSync(
      outPath,
      JSON.stringify({ schema_version: 1, count: bundled.length, rules: bundled }, null, 2) + "\n",
      "utf8"
    );
    console.log(`Wrote ${bundled.length} validated rule(s) to ${outPath}`);
  } else {
    console.log(`Validated ${bundled.length} rule(s) successfully.`);
  }
}

main();
