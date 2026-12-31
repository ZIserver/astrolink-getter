#!/usr/bin/env node
import { parseArgs } from "node:util";
import { pack } from "../src/pack.js";

const usage = `Usage: astrobox-pack pack [project] [--out path.abp] [--web path/to/source.html]

  project       Directory containing manifest.json (default: current directory)
  --out, -o     Output path relative to current directory (default: <project>/<name>.abp)
  --web         Build this HTML entry relative to project, then package it as web_entry
                (omit to package an already-built, self-contained web_entry)
  --help, -h    Show this help`;

try {
  const { values, positionals } = parseArgs({
    allowPositionals: true,
    options: {
      out: { type: "string", short: "o" },
      web: { type: "string" },
      help: { type: "boolean", short: "h" },
    },
  });
  if (values.help) {
    console.log(usage);
  } else {
    if (positionals[0] !== "pack" || positionals.length > 2) throw new Error(usage);
    const destination = await pack({ project: positionals[1], out: values.out, web: values.web });
    console.log(destination);
  }
} catch (error) {
  console.error(`astrobox-pack: ${error.message}`);
  process.exitCode = 1;
}
