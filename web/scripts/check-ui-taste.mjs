import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const currentDir = path.dirname(fileURLToPath(import.meta.url));
const pagesDir = path.resolve(currentDir, "../src/pages");
const excludedFiles = new Set(["ConfigIdePage.tsx"]);
const rawJsonFieldPattern =
  /<(?:Input|textarea)\b[\s\S]*?\bvalue=\s*\{[^}]*\b(?:match_json|settings_json|tls_json|transport_json|config_json)\b[^}]*\}/g;

function collectTsxFiles(dir) {
  const entries = readdirSync(dir, { withFileTypes: true });
  const files = [];
  for (const entry of entries) {
    const fullPath = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      files.push(...collectTsxFiles(fullPath));
    } else if (entry.isFile() && entry.name.endsWith(".tsx")) {
      files.push(fullPath);
    }
  }
  return files;
}

const violations = [];

for (const filePath of collectTsxFiles(pagesDir)) {
  const fileName = path.basename(filePath);
  if (excludedFiles.has(fileName)) continue;
  const content = readFileSync(filePath, "utf8");
  for (const match of content.matchAll(rawJsonFieldPattern)) {
    const index = match.index ?? 0;
    const line = content.slice(0, index).split("\n").length;
    violations.push(`${path.relative(process.cwd(), filePath)}:${line}: ${match[0].slice(0, 120)}`);
  }
}

if (violations.length > 0) {
  console.error("Raw *_json form input violations found:");
  for (const item of violations) {
    console.error(`  ${item}`);
  }
  process.exit(1);
}

console.log("UI taste check passed: 0 raw *_json form input violations.");
