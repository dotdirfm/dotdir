import {build} from "esbuild";
import {readFileSync, readdirSync, writeFileSync} from "node:fs";

const root = "node_modules/@zed-industries/vscode-langservers-extracted/packages/html/lib";
const {metafile} = await build({
    entryPoints: [root + "/node/htmlServerMain.js"],
    platform: "node", target: "node22", format: "cjs", bundle: true,
    minify: true, metafile: true, outfile: "server.cjs",
    mainFields: ["module", "main"],
    plugins: [{
        name: "inline-typescript-libraries",
        setup(build) {
            build.onLoad({filter: /\/modes\/javascriptLibs\.js$/}, () => {
                const dir = "node_modules/typescript/lib/";
                const libs = Object.fromEntries(readdirSync(dir).filter(name => /^lib.*\.d\.ts$/.test(name))
                    .map(name => [name, readFileSync(dir + name, "utf8")]));
                return {contents: `const libs=${JSON.stringify(libs)};exports.loadLibrary=name=>Object.hasOwn(libs,name)?libs[name]:"";`};
            });
        }
    }],
});
writeFileSync("meta.json", JSON.stringify(metafile));
