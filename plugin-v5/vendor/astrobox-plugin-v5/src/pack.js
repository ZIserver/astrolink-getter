import { createWriteStream } from "node:fs";
import { lstat, mkdir, mkdtemp, readFile, realpath, rename, rm } from "node:fs/promises";
import path from "node:path";
import { Transform } from "node:stream";
import { pipeline } from "node:stream/promises";
import yazl from "yazl";

const MiB = 1024 * 1024;
const MAX_HTML_BYTES = 8 * MiB;
const MAX_ARCHIVE_BYTES = 128 * MiB;
const MAX_UNPACKED_BYTES = 512 * MiB;
const MAX_FILES = 2048;
const PORTABLE_SEGMENT = /[<>:"/\\|?*\p{Cc}]|[. ]$/u;
const WINDOWS_DEVICE = /^(?:con|prn|aux|nul|(?:com|lpt)[1-9¹²³])$/i;
const RUNTIMES = new Set(["component", "javascript", "python"]);
const ZIP_OPTIONS = { mode: 0o100644, mtime: new Date("2000-01-02T00:00:00Z") };

function isPortableSegment(segment) {
  return segment.length > 0 && !PORTABLE_SEGMENT.test(segment) &&
    !WINDOWS_DEVICE.test(segment.split(".")[0].trimEnd());
}

function packagePath(value, field) {
  if (typeof value !== "string" || !value.split("/").every(isPortableSegment)) {
    throw new Error(`${field} must be a portable, relative file path with / separators: ${JSON.stringify(value)}`);
  }
  if (value.toLowerCase() === "manifest.json") {
    throw new Error(`${field} cannot refer to the root manifest.json`);
  }
  return value;
}

async function projectFile(root, name) {
  const parts = name.split("/");
  let absolute = root;
  for (const [index, part] of parts.entries()) {
    absolute = path.join(absolute, part);
    const info = await lstat(absolute).catch((cause) => {
      throw new Error(`Cannot read project file ${name}: ${cause.message}`, { cause });
    });
    if (index === parts.length - 1 ? info.isFile() : info.isDirectory()) {
      if (index === parts.length - 1) return { absolute, size: info.size };
    } else {
      throw new Error(`Expected a regular project file, not a symlink or directory: ${name}`);
    }
  }
}

function validateArchiveNames(names) {
  const seen = new Map();
  for (const name of names) {
    const parts = name.split("/");
    let prefix = "";
    for (const [index, part] of parts.entries()) {
      prefix += (index === 0 ? "" : "/") + part;
      const key = prefix.normalize("NFC").toLowerCase();
      const file = index === parts.length - 1;
      const prior = seen.get(key);
      if (prior && (prior.prefix !== prefix || prior.file || file)) {
        throw new Error(`Conflicting archive paths: ${prior.prefix} and ${prefix}`);
      }
      if (!prior) seen.set(key, { prefix, file });
    }
  }
}

function decodeUtf8(contents, name) {
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(contents);
  } catch (cause) {
    throw new Error(`${name} must be UTF-8`, { cause });
  }
}

function readManifest(raw) {
  const manifest = JSON.parse(decodeUtf8(raw, "manifest.json"));
  if (!manifest || typeof manifest !== "object" || Array.isArray(manifest) || manifest.api_level !== 5) {
    throw new Error("manifest.json must be an object with api_level: 5");
  }
  for (const field of ["name", "icon", "version", "description", "author", "website"]) {
    if (typeof manifest[field] !== "string") throw new Error(`${field} must be a string`);
  }
  const name = manifest.name;
  if (name !== name.trim() || !isPortableSegment(name)) {
    throw new Error("name must be a portable plugin name without surrounding whitespace");
  }
  if (!Number.isInteger(manifest.wasi_version) || manifest.wasi_version < 0 || manifest.wasi_version > 0xffffffff) {
    throw new Error("wasi_version must be an unsigned 32-bit integer (use 0 for script backends)");
  }
  if (manifest.runtime !== undefined && !RUNTIMES.has(manifest.runtime)) {
    throw new Error("runtime must be component, javascript, or python");
  }
  if (!Array.isArray(manifest.permissions) || !manifest.permissions.every((item) => typeof item === "string")) {
    throw new Error("permissions must be an array of strings");
  }
  packagePath(manifest.entry, "entry");
  const runtime = manifest.runtime ?? "component";
  const extensions = { component: [".wasm"], javascript: [".mjs", ".js"], python: [".py"] };
  if (!extensions[runtime].some((extension) => manifest.entry.endsWith(extension))) {
    throw new Error(`entry does not match runtime ${runtime}`);
  }
  if (manifest.icon !== "") packagePath(manifest.icon, "icon");
  if (manifest.web_entry !== undefined) {
    packagePath(manifest.web_entry, "web_entry");
    if (!manifest.web_entry.endsWith(".html") || manifest.web_entry === manifest.entry || manifest.web_entry === manifest.icon) {
      throw new Error("web_entry must be a distinct .html file");
    }
  }
  const extras = manifest.additional_files === undefined ? [] : manifest.additional_files;
  if (!Array.isArray(extras)) throw new Error("additional_files must be an array of file paths");
  for (const item of extras) packagePath(item, "additional_files entry");
  // Marketplace consumers already copy additional_files, even if they do not know web_entry.
  manifest.additional_files = [...new Set([...extras, ...(manifest.web_entry ? [manifest.web_entry] : [])])];
  return manifest;
}

function validateHtml(contents, name) {
  if (contents.byteLength > MAX_HTML_BYTES) throw new Error(`${name} exceeds the 8 MiB HTML limit`);
  if (!decodeUtf8(contents, name).trim()) throw new Error(`${name} is empty`);
  return contents;
}

async function buildWeb(source) {
  const [{ build }, { viteSingleFile }] = await Promise.all([
    import("vite"), import("vite-plugin-singlefile"),
  ]);
  const result = await build({
    root: path.dirname(source),
    base: "./",
    configFile: false,
    envFile: false,
    publicDir: false,
    logLevel: "warn",
    css: { postcss: { plugins: [] } },
    plugins: [viteSingleFile({ removeViteModuleLoader: true })],
    build: {
      write: false,
      modulePreload: false,
      rolldownOptions: { input: source },
    },
  });
  const output = result.output;
  if (!output || output.length !== 1 || output[0].type !== "asset" || !output[0].fileName.endsWith(".html")) {
    const files = output?.map(({ fileName }) => fileName).join(", ") || "none";
    throw new Error(`Web build must emit only one HTML file (emitted: ${files}). Import assets so they can be inlined.`);
  }
  return validateHtml(Buffer.from(output[0].source), "Built web_entry");
}

async function writeArchive(destination, files) {
  const tempDirectory = await mkdtemp(path.join(path.dirname(destination), ".astrobox-pack-"));
  try {
    const temporary = path.join(tempDirectory, "package.abp");
    const zip = new yazl.ZipFile();
    zip.on("error", (error) => zip.outputStream.destroy(error));
    for (const [name, file] of files) {
      if (file.contents) zip.addBuffer(file.contents, name, ZIP_OPTIONS);
      else zip.addFile(file.absolute, name, ZIP_OPTIONS);
    }
    zip.end();
    let bytesWritten = 0;
    await pipeline(zip.outputStream, new Transform({
      transform(chunk, _encoding, callback) {
        bytesWritten += chunk.length;
        if (bytesWritten > MAX_ARCHIVE_BYTES) callback(new Error("Package exceeds the 128 MiB ZIP limit"));
        else callback(null, chunk);
      },
    }), createWriteStream(temporary, { flags: "wx" }));
    await rename(temporary, destination);
  } finally {
    await rm(tempDirectory, { recursive: true, force: true });
  }
}

export async function pack({ project = ".", out, web } = {}) {
  const root = await realpath(project);
  const inputManifest = await projectFile(root, "manifest.json");
  if (inputManifest.size > MAX_UNPACKED_BYTES) throw new Error("manifest.json exceeds the package size limit");
  const manifest = readManifest(await readFile(inputManifest.absolute));
  const names = [...new Set([manifest.entry, manifest.icon, ...manifest.additional_files].filter(Boolean))].sort();
  if (names.length + 1 > MAX_FILES) throw new Error(`Package exceeds the ${MAX_FILES}-file limit`);
  validateArchiveNames(["manifest.json", ...names]);
  let source;
  if (web !== undefined) {
    if (!manifest.web_entry) throw new Error("--web requires web_entry in manifest.json");
    const webPath = packagePath(web, "--web");
    if (!webPath.endsWith(".html")) throw new Error("--web must point to a .html source file");
    source = await projectFile(root, webPath);
  }

  const manifestContents = Buffer.from(JSON.stringify(manifest, null, 2) + "\n");
  const files = new Map([["manifest.json", { contents: manifestContents }]]);
  let totalBytes = manifestContents.length;
  for (const name of names) {
    const file = source && name === manifest.web_entry ? source : await projectFile(root, name);
    if (name === manifest.web_entry) {
      if (!source && file.size > MAX_HTML_BYTES) throw new Error(`${name} exceeds the 8 MiB HTML limit`);
      file.contents = source ? await buildWeb(source.absolute) : validateHtml(await readFile(file.absolute), name);
    }
    totalBytes += file.contents?.length ?? file.size;
    if (totalBytes > MAX_UNPACKED_BYTES) throw new Error("Package exceeds the 512 MiB unpacked limit");
    files.set(name, file);
  }

  const outputPath = out === undefined ? path.join(root, `${manifest.name}.abp`) : path.resolve(out);
  if (!outputPath.endsWith(".abp")) throw new Error("--out must name a .abp file");
  await mkdir(path.dirname(outputPath), { recursive: true });
  const destination = path.join(await realpath(path.dirname(outputPath)), path.basename(outputPath));
  const fileKey = (file) => file.normalize("NFC").toLowerCase();
  if ([inputManifest, ...files.values()].some(({ absolute }) => absolute && fileKey(absolute) === fileKey(destination))) {
    throw new Error("--out would overwrite a package input file");
  }
  await writeArchive(destination, files);
  return destination;
}
