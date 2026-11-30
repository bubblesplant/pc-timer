import { execFileSync } from 'node:child_process'
import { readFileSync, writeFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

const frontendManifest = new URL('../package.json', import.meta.url)
const tauriConfig = new URL('../src-tauri/tauri.conf.json', import.meta.url)
const cargoManifest = new URL('../src-tauri/Cargo.toml', import.meta.url)
const { version } = JSON.parse(readFileSync(frontendManifest, 'utf8'))

if (typeof version !== 'string' || !/^\d+\.\d+\.\d+$/.test(version)) {
  throw new Error(`Expected a stable app version (X.Y.Z), got ${version}`)
}

function updateVersion(path, pattern) {
  const source = readFileSync(path, 'utf8')
  if (!pattern.test(source)) {
    throw new Error(`Version field not found in ${fileURLToPath(path)}`)
  }
  return source.replace(pattern, (_, prefix) => `${prefix}${version}`)
}

const updatedConfig = updateVersion(tauriConfig, /^( {2}"version": ")\d+\.\d+\.\d+(?=",$)/m)
const updatedManifest = updateVersion(
  cargoManifest,
  /^(\[package\]\r?\nname = "pc-timer"\r?\nversion = ")\d+\.\d+\.\d+(?="$)/m,
)

writeFileSync(tauriConfig, updatedConfig)
writeFileSync(cargoManifest, updatedManifest)
execFileSync('cargo', ['update', '--workspace', '--manifest-path', fileURLToPath(cargoManifest)], {
  stdio: 'inherit',
})
