// The full-stack test run: builds the website, builds the server with it
// embedded, checks that the committed server types are current, and runs
// the full-stack Playwright tests against the real server.
//
//   npm run test:fullstack [-- <playwright arguments>]
//
// Needs Rust (cargo) and Google Chrome. The server and the test kit's
// stand-in for Apple and iCloud are built in debug mode in CARGO_TARGET_DIR
// (default: the repository's target/).
import { execFileSync, spawnSync } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const web = join(dirname(fileURLToPath(import.meta.url)), '..')
const repository = join(web, '..')
const targetDir = process.env.CARGO_TARGET_DIR ?? join(repository, 'target')
const binary = join(targetDir, 'debug', 'icloud-vault')

function run(command, args, options = {}) {
  console.log(`\n$ ${command} ${args.join(' ')}`)
  const result = spawnSync(command, args, { stdio: 'inherit', ...options })
  if (result.status !== 0) process.exit(result.status ?? 1)
}

run('npm', ['run', 'build'], { cwd: web })
run('cargo', ['build', '-p', 'icloud-vault', '--bin', 'icloud-vault'], {
  cwd: repository,
  env: { ...process.env, CARGO_TARGET_DIR: targetDir, ICV_WEB_DIST: join(web, 'dist') },
})
// The test kit's stand-in for Apple and iCloud Photos (docs/testing-stand-in.md),
// and the example analysis service (examples/webhook-tagger).
run('cargo', ['build', '-p', 'icv-testkit', '--bin', 'icv-stand-in'], {
  cwd: repository,
  env: { ...process.env, CARGO_TARGET_DIR: targetDir },
})
run('cargo', ['build', '-p', 'icv-example-tagger'], {
  cwd: repository,
  env: { ...process.env, CARGO_TARGET_DIR: targetDir },
})

// The committed server types must match the server being tested.
const scratch = mkdtempSync(join(tmpdir(), 'icv-openapi-'))
try {
  const document = join(scratch, 'openapi.json')
  writeFileSync(document, execFileSync(binary, ['openapi'], { encoding: 'utf8' }))
  const committed = readFileSync(join(web, 'src/api/generated/server.ts'), 'utf8')
  run('node', ['scripts/openapi-types.mjs', document], { cwd: web })
  run('npx', ['prettier', '--write', 'src/api/generated/server.ts'], { cwd: web })
  const fresh = readFileSync(join(web, 'src/api/generated/server.ts'), 'utf8')
  if (fresh !== committed) {
    console.error(
      '\nsrc/api/generated/server.ts was out of date and has been regenerated: review and commit it.',
    )
    process.exit(1)
  }
} finally {
  rmSync(scratch, { recursive: true, force: true })
}

run(
  'npx',
  ['playwright', 'test', '-c', 'playwright.fullstack.config.ts', ...process.argv.slice(2)],
  {
    cwd: web,
    env: {
      ...process.env,
      ICV_SERVER_BIN: binary,
      ICV_STANDIN_BIN: join(targetDir, 'debug', 'icv-stand-in'),
      ICV_TAGGER_BIN: join(targetDir, 'debug', 'icv-example-tagger'),
    },
  },
)
