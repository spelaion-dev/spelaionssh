// Fails the build when a value given to a text of the interface is an object (SSH-352): i18next
// writes it as "[object Object]", and TypeScript lets it through, because `t()` takes a value of
// any type. Every call of a `t` is looked at with its types: what its `{{placeholders}}` get
// must be text, a number or another plain value.
import { dirname, join, relative, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import ts from "typescript";

/** Whether a value of `type` could be an object when the text is written. */
function mayBeObject(checker, type) {
  if (type.isUnion()) return type.types.some((one) => mayBeObject(checker, one));
  // A branded text (`string & { … }`) is a text.
  if (type.isIntersection()) return type.types.every((one) => mayBeObject(checker, one));
  if (type.flags & ts.TypeFlags.TypeParameter) {
    const limit = checker.getBaseConstraintOfType(type);
    return limit !== undefined && limit !== type && mayBeObject(checker, limit);
  }
  return (type.flags & (ts.TypeFlags.Object | ts.TypeFlags.NonPrimitive)) !== 0;
}

/** Whether `callee` is a `t`: i18next's own, by its type, or a function called `t`. */
function isTranslator(checker, callee) {
  if (ts.isIdentifier(callee) && callee.text === "t") return true;
  const name = checker.getTypeAtLocation(callee).aliasSymbol?.name ?? checker.getTypeAtLocation(callee).symbol?.name;
  return name === "TFunction";
}

/** The values of `program`'s own texts that may be an object: `{ file, line, text }` for each. */
export function objectValues(program) {
  const checker = program.getTypeChecker();
  const found = [];
  for (const source of program.getSourceFiles()) {
    if (source.isDeclarationFile || program.isSourceFileFromExternalLibrary(source)) continue;
    const visit = (node) => {
      if (ts.isCallExpression(node) && isTranslator(checker, node.expression)) {
        for (const values of node.arguments.slice(1)) {
          const type = checker.getTypeAtLocation(values);
          for (const one of type.isUnion() ? type.types : [type]) {
            if (!(one.flags & ts.TypeFlags.Object)) continue;
            const kinds = [
              ...checker.getPropertiesOfType(one).map((value) => [value.name, checker.getTypeOfSymbolAtLocation(value, values)]),
              ...checker.getIndexInfosOfType(one).map((index) => ["a value", index.type]),
            ];
            for (const [name, kind] of kinds) {
              if (!mayBeObject(checker, kind)) continue;
              const { line } = source.getLineAndCharacterOfPosition(values.getStart());
              found.push({ file: source.fileName, line: line + 1, text: `${name}: ${checker.typeToString(kind)}` });
            }
          }
        }
      }
      ts.forEachChild(node, visit);
    };
    visit(source);
  }
  return found;
}

function main() {
  const root = resolve(import.meta.dirname, "..");
  const file = join(root, "tsconfig.json");
  const { config, error } = ts.readConfigFile(file, ts.sys.readFile);
  if (error) throw new Error(ts.flattenDiagnosticMessageText(error.messageText, "\n"));
  const { fileNames, options } = ts.parseJsonConfigFileContent(config, ts.sys, dirname(file));
  const found = objectValues(ts.createProgram(fileNames, options));
  if (found.length > 0) {
    console.error(
      `A text of the interface is given an object, which it would show as "[object Object]":\n${found
        .map((f) => `${relative(root, f.file).replaceAll("\\", "/")}:${f.line}: ${f.text}`)
        .join("\n")}`,
    );
    process.exitCode = 1;
  } else {
    console.log("Text values: no text is given an object.");
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main();
