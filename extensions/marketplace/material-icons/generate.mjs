// The upstream generator is a build dependency only.
import {availableIconPacks, generateManifest} from 'material-icon-theme'
import {readFileSync} from 'node:fs'
import {strict as assert} from 'node:assert'

const pkg = JSON.parse(readFileSync(new URL('./node_modules/material-icon-theme/package.json',import.meta.url)))
const upstream = JSON.parse(readFileSync(new URL('./upstream.json',import.meta.url)))
assert.equal(pkg.version, upstream.version)
assert.equal(pkg.license, 'MIT')
const packs = Object.fromEntries(['default',...availableIconPacks].map(pack => {
  assert.match(pack,/^[a-z0-9_]+$/)
  const theme = generateManifest(pack === 'default' ? undefined : {activeIconPack:pack})
  return [pack,theme]
}))
process.stdout.write(JSON.stringify({
  packs, none:generateManifest({activeIconPack:'none'}), settings:pkg.contributes.configuration.properties,
  commands:pkg.contributes.commands.map(c=>c.command).sort()
}))
