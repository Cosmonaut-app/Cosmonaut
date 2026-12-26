/**
 * Writes the licenses of everything the app ships into the built frontend, which
 * Tauri embeds in the app. `tauri build` runs this after `npm run build`; it is
 * generated on every build so it cannot fall behind the lockfiles.
 *
 * Fails when a package declares no license, rather than leaving it out quietly.
 */
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

const OUTPUT = "dist/third-party-notices.txt";
const LICENSE_FILE = /^(licen[sc]e|copying|copyright|notice|unlicense|third-?party-?notices)/i;
// Build-time packages whose own code or styles end up in the built frontend.
const EMBEDDED_DEV_PACKAGES = ["tailwindcss", "shadcn"];

const MIT = `Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.`;

const BSD_3 = `Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this
   list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice,
   this list of conditions and the following disclaimer in the documentation
   and/or other materials provided with the distribution.

3. Neither the name of the copyright holder nor the names of its contributors
   may be used to endorse or promote products derived from this software without
   specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND
ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED
WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE FOR
ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES
(INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES;
LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON
ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.`;

function licenseTexts(directory) {
  return readdirSync(directory, { withFileTypes: true })
    .filter((entry) => entry.isFile() && LICENSE_FILE.test(entry.name))
    .map((entry) => readFileSync(join(directory, entry.name), "utf8").replace(/\r\n/g, "\n").trim())
    .filter(Boolean);
}

function npmPackages() {
  const { packages } = JSON.parse(readFileSync("package-lock.json", "utf8"));
  const found = [];
  for (const [path, entry] of Object.entries(packages)) {
    const name = path.split("node_modules/").pop();
    const embedded = EMBEDDED_DEV_PACKAGES.some((dev) => path === `node_modules/${dev}`);
    if (!path || (entry.dev && !embedded)) continue;
    if (!existsSync(path)) {
      if (entry.optional || entry.devOptional || entry.peer) continue;
      throw new Error(`${path} is not installed; run npm ci first`);
    }
    const manifest = JSON.parse(readFileSync(join(path, "package.json"), "utf8"));
    const author = typeof manifest.author === "string" ? manifest.author : manifest.author?.name;
    found.push({
      name,
      version: entry.version,
      license: entry.license ?? manifest.license,
      holder: author,
      url: `https://www.npmjs.com/package/${name}/v/${entry.version}`,
      texts: licenseTexts(path),
    });
  }
  return found;
}

function cargoPackages() {
  const run = (command, args) =>
    execFileSync(command, args, { encoding: "utf8", maxBuffer: 256 * 1024 * 1024 });
  // Set by `tauri build`; without it, describe a build for this machine.
  const target =
    process.env.TAURI_ENV_TARGET_TRIPLE || run("rustc", ["-vV"]).match(/^host: (.+)$/m)[1];
  const metadata = JSON.parse(
    run("cargo", [
      "metadata",
      "--manifest-path=src-tauri/Cargo.toml",
      "--locked",
      "--format-version=1",
      `--filter-platform=${target}`,
    ]),
  );
  const nodes = new Map(metadata.resolve.nodes.map((node) => [node.id, node]));
  const reached = new Set();
  const pending = [metadata.resolve.root];
  while (pending.length > 0) {
    const id = pending.pop();
    if (reached.has(id)) continue;
    reached.add(id);
    // `kind: null` is a normal dependency; build and test ones are not shipped.
    for (const dep of nodes.get(id).deps) {
      if (dep.dep_kinds.some(({ kind }) => kind === null)) pending.push(dep.pkg);
    }
  }
  const found = metadata.packages
    .filter((pkg) => reached.has(pkg.id) && pkg.source)
    .map((pkg) => ({
      name: pkg.name,
      version: pkg.version,
      license: pkg.license ?? (pkg.license_file && "see license text"),
      holder: pkg.authors.map((author) => author.replace(/\s*<.*>/, "")).join(", "),
      url: `https://crates.io/crates/${pkg.name}/${pkg.version}`,
      texts: licenseTexts(dirname(pkg.manifest_path)),
    }));
  return { target, found };
}

/** The standard text of a declared license, for packages that ship no license file. */
function standardText(pkg, all) {
  const holder = `Copyright (c) ${pkg.holder || `the ${pkg.name} authors`}`;
  const options = pkg.license.split(/\s+OR\s+|\//).map((id) => id.replace(/[()]/g, "").trim());
  if (options.includes("MIT")) return `MIT License\n\n${holder}\n\n${MIT}`;
  if (options.includes("BSD-3-Clause")) return `BSD 3-Clause License\n\n${holder}\n\n${BSD_3}`;
  if (options.includes("Apache-2.0")) return readFileSync("LICENSE", "utf8").trim();
  const sameLicense = all.find((other) => other.license === pkg.license && other.texts.length > 0);
  if (sameLicense) return sameLicense.texts[0];
  throw new Error(`No license text for ${pkg.name} ${pkg.version} (${pkg.license})`);
}

const { target, found: crates } = cargoPackages();
const packages = [...npmPackages(), ...crates].sort(
  (a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version),
);

const undeclared = packages.filter((pkg) => !pkg.license);
if (undeclared.length > 0) {
  throw new Error(`No declared license: ${undeclared.map((pkg) => pkg.name).join(", ")}`);
}

// Many packages share one text word for word; print each text once.
const byText = new Map();
for (const pkg of packages) {
  const texts = pkg.texts.length > 0 ? pkg.texts : [standardText(pkg, packages)];
  for (const text of texts) {
    if (!byText.has(text)) byText.set(text, new Set());
    byText.get(text).add(`${pkg.name} ${pkg.version}`);
  }
}

const rule = "=".repeat(80);
const lines = [
  "THIRD-PARTY NOTICES",
  "",
  "Cosmonaut is licensed under the Apache License 2.0. It includes the third-party",
  "software listed here, each under its own license. The source code of every package,",
  "including those under the Mozilla Public License 2.0, is available at its link.",
  "",
  ...packages.map((pkg) => `${pkg.name} ${pkg.version} (${pkg.license})\n    ${pkg.url}`),
  "",
];
for (const [text, names] of byText) {
  lines.push(rule, [...names].join(", "), rule, "", text, "");
}
writeFileSync(OUTPUT, `${lines.join("\n")}\n`);
console.log(`${OUTPUT}: ${packages.length} packages, ${byText.size} license texts, for ${target}`);
