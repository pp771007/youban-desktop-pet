# 在乾淨的機器上跑設定畫面的測試（crates/petsettings/ui-tests/settings.test.mjs）：先裝 Playwright 與 Chromium。
# ci.yml 與 release.yml 都叫這支。本機裝過 Playwright 的話，直接 node 跑那支測試就好。
$ErrorActionPreference = 'Stop'

# 換版本前先在本機用新版跑過一次。
$PlaywrightVersion = '1.61.1'
$testDir = Join-Path $PSScriptRoot '..\crates\petsettings\ui-tests'

# 裝在測試旁邊：node 從測試檔所在的資料夾往上找套件。不寫 package.json，版本只記在上面那行。
npm install --prefix $testDir --no-save --no-package-lock "playwright@$PlaywrightVersion"
if ($LASTEXITCODE) { throw "npm install playwright@$PlaywrightVersion failed" }
& (Join-Path $testDir 'node_modules\.bin\playwright.cmd') install chromium
if ($LASTEXITCODE) { throw 'playwright install chromium failed' }

node (Join-Path $testDir 'settings.test.mjs')
exit $LASTEXITCODE
