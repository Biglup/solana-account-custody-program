//
// Copyright 2026 IOG.
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

/**
 * Generates `src/generated` from the program's Anchor IDL with Codama.
 *
 * The IDL is the one `anchor build` writes to `target/idl`. Every
 * `passkeys` argument defaults to an empty list, every token program must
 * be given, SPL Token or Token-2022, rather than default to SPL Token, the
 * grant PDA is added next to the PDAs found in the IDL, and each generated
 * file starts with the repository's license header.
 *
 * @module
 */

import { readdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { rootNodeFromAnchor, type AnchorIdl } from "@codama/nodes-from-anchor";
import { renderVisitor } from "@codama/renderers-js";
import {
  addPdasVisitor,
  arrayValueNode,
  assertIsNode,
  bottomUpTransformerVisitor,
  constantPdaSeedNodeFromString,
  createFromRoot,
  instructionAccountNode,
  instructionArgumentNode,
  numberTypeNode,
  publicKeyTypeNode,
  variablePdaSeedNode,
} from "codama";

/** Folder of the package, where `package.json` lives. */
const PACKAGE = join(import.meta.dirname, "..");

/** Path of the Anchor IDL of the program. */
const IDL = join(PACKAGE, "../../target/idl/account_custody.json");

/** Folder of the generated sources. */
const GENERATED = join(PACKAGE, "src/generated");

/** Number of leading lines of this file that hold the license header. */
const HEADER_LINES = 14;

/** Returns the paths of every file under `folder`. */
async function files(folder: string): Promise<string[]> {
  const entries = await readdir(folder, { recursive: true, withFileTypes: true });
  return entries
    .filter((entry) => entry.isFile())
    .map((entry) => join(entry.parentPath, entry.name));
}

const idl = JSON.parse(await readFile(IDL, "utf8")) as AnchorIdl;
const codama = createFromRoot(rootNodeFromAnchor(idl));

codama.update(
  bottomUpTransformerVisitor([
    {
      select: "[instructionArgumentNode]passkeys",
      transform: (node) => {
        assertIsNode(node, "instructionArgumentNode");
        return instructionArgumentNode({
          ...node,
          defaultValue: arrayValueNode([]),
          defaultValueStrategy: "optional",
        });
      },
    },
    {
      select: "[instructionAccountNode]tokenProgram",
      transform: (node) => {
        assertIsNode(node, "instructionAccountNode");
        return instructionAccountNode({ ...node, defaultValue: undefined });
      },
    },
  ]),
);
codama.update(
  addPdasVisitor({
    accountCustody: [
      {
        name: "grant",
        docs: ["A grant of an account, at the grant id."],
        seeds: [
          constantPdaSeedNodeFromString("utf8", "grant"),
          variablePdaSeedNode("account", publicKeyTypeNode(), "The account key."),
          variablePdaSeedNode("grantId", numberTypeNode("u64"), "The grant id."),
        ],
      },
    ],
  }),
);

await codama.accept(
  renderVisitor(PACKAGE, {
    importExtension: "js",
    kitImportStrategy: "rootOnly",
    syncPackageJson: false,
  }),
);

const source = await readFile(import.meta.filename, "utf8");
const header = source.split("\n").slice(0, HEADER_LINES).join("\n");
for (const path of await files(GENERATED)) {
  const content = await readFile(path, "utf8");
  await writeFile(path, `${header}\n\n${content.trimStart()}`);
}
