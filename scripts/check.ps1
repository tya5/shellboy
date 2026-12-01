$ErrorActionPreference = 'Stop'
Push-Location (Join-Path $PSScriptRoot '..')
try {
    & python scripts/check-test-layout.py
    if ($LASTEXITCODE -ne 0) { throw 'integration layout check failed' }
    & python -m unittest discover -s scripts/tests
    if ($LASTEXITCODE -ne 0) { throw 'timing runner checks failed' }
    & cargo fmt --all -- --check
    if ($LASTEXITCODE -ne 0) { throw 'cargo fmt failed' }
    & cargo clippy --locked --workspace --all-targets -- -D warnings
    if ($LASTEXITCODE -ne 0) { throw 'cargo clippy failed' }
    & cargo test --locked --workspace --all-targets
    if ($LASTEXITCODE -ne 0) { throw 'cargo test failed' }
    & cargo test --locked --features test-db-observation --test db_observation_feature
    if ($LASTEXITCODE -ne 0) { throw 'DB observation integration test failed' }
} finally {
    Pop-Location
}
