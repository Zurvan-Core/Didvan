import { test } from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { spawnSync } from "node:child_process";
import { tunnelInstaller } from "../src/lib/tunnel-installer.ts";

const digest = createHash("sha256").update("fixture").digest("hex");
const panel = "https://panel.test/control";

test("local staging sends --stage as the first installer argument", () => {
  for (const commands of [tunnelInstaller(panel), tunnelInstaller(panel, "bad"), tunnelInstaller("http://panel.test", digest)]) {
    assert.equal(commands.hosted, false);
    assert.equal(commands.stage, "sudo bash ./tht-install.sh --stage");
    assert.equal(commands.standalone, "sudo bash ./tht-install.sh");
  }
});

function simulate(command, fixture) {
  const fake = [
    'curl() { printf "%s" "$FIXTURE" > "$5"; printf "%s\\n" "$6"; }',
    'sudo() { shift 2; printf "sudo %s\\n" "$*"; }',
  ].join("\n");
  return spawnSync("bash", ["-c", fake + "\n" + command], {
    encoding: "utf8", env: { PATH: "/usr/bin:/bin", FIXTURE: fixture },
  });
}

test("hosted commands verify the installer and preserve the panel prefix", () => {
  const commands = tunnelInstaller(panel, digest);
  assert.equal(commands.hosted, true);
  for (const [command, args] of [[commands.stage, "--stage"], [commands.standalone, ""], [commands.enroll, "--managed-updates panel --url " + panel]]) {
    const result = simulate(command, "fixture");
    assert.equal(result.status, 0, result.stderr);
    assert.equal(result.stdout, panel + "/tht-install.sh\nsudo " + args + "\n");
    const changed = simulate(command, "modified");
    assert.notEqual(changed.status, 0);
    assert.doesNotMatch(changed.stdout, /sudo /);
  }
});
