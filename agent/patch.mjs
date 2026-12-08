// Turns a clean OpenCode checkout (tag in agent/UPSTREAM) into Stowaway Agent.
// Every change is a literal replacement that must match exactly; if upstream moved code, the build stops here.
// Run from the repo root: node agent/patch.mjs <path-to-opencode-checkout>
import fs from "node:fs";
import path from "node:path";

const root = path.resolve(process.argv[2] ?? "agent-src");
const APP = "stowaway-agent";

const edits = [
  // Own data, config, cache and state folders: never shares files with an installed OpenCode.
  ["packages/util/src/global.ts", `const app = "opencode"`, `const app = "${APP}"`],
  // Own system/MDM policy locations.
  ["packages/core/src/config/discovery.ts", `AbsolutePath.make("/Library/Application Support/opencode")`, `AbsolutePath.make("/Library/Application Support/${APP}")`],
  ["packages/core/src/config/discovery.ts", `ProgramData", "opencode"))`, `ProgramData", "${APP}"))`],
  ["packages/core/src/config/discovery.ts", `AbsolutePath.make("/etc/opencode")`, `AbsolutePath.make("/etc/${APP}")`],
  ["packages/core/src/config/discovery.ts", `user, "ai.opencode.managed.plist")`, `user, "app.stowaway.agent.managed.plist")`],
  ["packages/core/src/config/discovery.ts", `"/Library/Managed Preferences/ai.opencode.managed.plist"`, `"/Library/Managed Preferences/app.stowaway.agent.managed.plist"`],
  // Project id cache inside the user's .git folder.
  ["packages/core/src/git.ts", `path.join(commonDir, "opencode"),`, `path.join(commonDir, "${APP}"),`],
  ["packages/core/src/project.ts", `path.join(dir, "opencode")).pipe(`, `path.join(dir, "${APP}")).pipe(`],
  // Shell output capture files.
  ["packages/core/src/shell/capture.ts", "`opencode-shell-${projectID}`, `${id}.out`)", "`" + APP + "-shell-${projectID}`, `${id}.out`)"],
  ["packages/core/src/shell/capture.ts", `path.posix.join(home, ".cache", "opencode", "shell", \`\${id}.out\`)`, `path.posix.join(home, ".cache", "${APP}", "shell", \`\${id}.out\`)`],
  ["packages/core/src/shell/capture.ts", "`/tmp/opencode-shell-${projectID}/${id}.out`", "`/tmp/" + APP + "-shell-${projectID}/${id}.out`"],
];

let failed = 0;
for (const [file, from, to] of edits) {
  const p = path.join(root, file);
  const text = fs.readFileSync(p, "utf8");
  if (text.includes(to) && !text.includes(from)) { console.log("already patched:", file); continue; }
  const count = text.split(from).length - 1;
  if (count !== 1) { console.error(`PATCH FAILED (${count} matches): ${file}\n  ${from}`); failed++; continue; }
  fs.writeFileSync(p, text.replace(from, to));
  console.log("patched:", file);
}
if (failed) process.exit(1);
console.log(`Stowaway Agent patches applied (${edits.length}).`);
