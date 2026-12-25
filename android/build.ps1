<#
.SYNOPSIS
  Builds a debug-signed RustBox phone APK without Gradle.

.DESCRIPTION
  cargo-ndk (Rust -> librustbox_phone.so)  +  javac/d8 (miniquad's MainActivity)
  +  aapt2 (manifest)  +  zipalign  +  apksigner (debug keystore).
  Everything generated lives in android\build (gitignored). The result is also put next to the
  agent (target\<profile>\phone), which hands it to the phones over Wi-Fi.

.PARAMETER Abi       arm64-v8a (default, real phones) or x86_64 (emulator; needs
                     `rustup target add x86_64-linux-android`).
.PARAMETER Profile   release (default) or debug.
.PARAMETER Platform  Android API level used for the NDK sysroot and minSdk (default 26).
.PARAMETER Install   Also `adb install -r` the APK on the connected device.
#>
param(
    [ValidateSet('arm64-v8a', 'x86_64')][string]$Abi = 'arm64-v8a',
    [ValidateSet('release', 'debug')][string]$Profile = 'release',
    [int]$Platform = 26,
    [switch]$Install
)
$ErrorActionPreference = 'Stop'
$Root    = Resolve-Path (Join-Path $PSScriptRoot '..')
$Android = $PSScriptRoot
$Build   = Join-Path $Android 'build'
$Package = 'com.rustbox.phone'
$LibName = 'rustbox_phone'
$TargetSdk = 34

function Step($m) { Write-Host "==> $m" -ForegroundColor Cyan }
function Run {
    # Run a native command, fail on non-zero exit.
    param([string]$Exe, [string[]]$Arguments)
    & $Exe @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Exe failed with exit code $LASTEXITCODE" }
}

# ---- locate tools ---------------------------------------------------------
$Sdk = $env:ANDROID_HOME
if (-not $Sdk) { $Sdk = $env:ANDROID_SDK_ROOT }
if (-not $Sdk) { $Sdk = Join-Path $env:LOCALAPPDATA 'Android\Sdk' }
if (-not (Test-Path $Sdk)) { throw "Android SDK not found (set ANDROID_HOME). Looked in $Sdk" }

$Ndk = $env:ANDROID_NDK_HOME
if (-not $Ndk) {
    $Ndk = Get-ChildItem (Join-Path $Sdk 'ndk') -Directory | Sort-Object Name -Descending | Select-Object -First 1 -ExpandProperty FullName
}
if (-not $Ndk -or -not (Test-Path $Ndk)) { throw 'Android NDK not found (install one under <sdk>\ndk or set ANDROID_NDK_HOME).' }

$BuildTools = Get-ChildItem (Join-Path $Sdk 'build-tools') -Directory |
    Where-Object { (Test-Path (Join-Path $_.FullName 'aapt2.exe')) -and (Test-Path (Join-Path $_.FullName 'd8.bat')) } |
    Sort-Object { [version]($_.Name -replace '[^0-9.]', '') } -Descending | Select-Object -First 1
if (-not $BuildTools) { throw 'No build-tools with aapt2 + d8 found.' }
$BT = $BuildTools.FullName

$AndroidJar = Get-ChildItem (Join-Path $Sdk 'platforms') -Directory |
    Where-Object { $_.Name -match '^android-(\d+)$' -and [int]$Matches[1] -ge 26 } |
    Sort-Object { [int]($_.Name -replace 'android-', '') } | Select-Object -First 1 |
    ForEach-Object { Join-Path $_.FullName 'android.jar' }
if (-not $AndroidJar -or -not (Test-Path $AndroidJar)) { throw 'No android.jar (platform >= 26) found.' }

$Javac = $null
foreach ($cand in @($env:JAVA_HOME, 'C:\Program Files\Android\Android Studio\jbr')) {
    if ($cand -and (Test-Path (Join-Path $cand 'bin\javac.exe'))) { $Javac = Join-Path $cand 'bin'; break }
}
if (-not $Javac) {
    $cmd = Get-Command javac -ErrorAction SilentlyContinue
    if ($cmd) { $Javac = Split-Path $cmd.Source }
}
if (-not $Javac) { throw 'javac not found (set JAVA_HOME to a JDK 17/21).' }
$env:JAVA_HOME = Split-Path $Javac

Write-Host "SDK        $Sdk"
Write-Host "NDK        $Ndk"
Write-Host "build-tools $($BuildTools.Name)"
Write-Host "android.jar $AndroidJar"
Write-Host "JDK        $env:JAVA_HOME"

# ---- 1. Rust shared library -----------------------------------------------
Step "cargo ndk ($Abi, $Profile, API $Platform)"
$env:ANDROID_HOME = $Sdk
$env:ANDROID_NDK_HOME = $Ndk
$JniLibs = Join-Path $Build 'jniLibs'
$cargoArgs = @('ndk', '-t', $Abi, '--platform', "$Platform", '-o', $JniLibs, 'build', '-p', 'rustbox-phone', '--lib')
if ($Profile -eq 'release') { $cargoArgs += '--release' }
Push-Location $Root
# panic messages contain source paths: leave the name of the user out of them
$env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE=~"
try { Run 'cargo' $cargoArgs } finally { Pop-Location }
$So = Join-Path $JniLibs "$Abi\lib$LibName.so"
if (-not (Test-Path $So)) { throw "missing $So" }
# phones download this file: leave the symbol table out
Run (Join-Path $Ndk 'toolchains\llvm\prebuilt\windows-x86_64\bin\llvm-strip.exe') @('--strip-unneeded', $So)

# ---- 2. Java glue (miniquad's activity, package + library name filled in) --
Step 'java sources from miniquad'
# JavaScriptSerializer is case-sensitive; ConvertFrom-Json in Windows PowerShell 5.1 chokes on feature keys like 'USB'/'usb'.
Add-Type -AssemblyName System.Web.Extensions
$json = (& cargo metadata --format-version 1 --manifest-path (Join-Path $Root 'Cargo.toml')) -join "`n"
$ser = New-Object System.Web.Script.Serialization.JavaScriptSerializer
$ser.MaxJsonLength = [int]::MaxValue
$meta = $ser.DeserializeObject($json)
$mq = $meta['packages'] | Where-Object { $_['name'] -eq 'miniquad' } | Select-Object -First 1
if (-not $mq) { throw 'miniquad is not in the dependency graph' }
$MqJava = Join-Path (Split-Path $mq['manifest_path']) 'java'
$JavaDir = Join-Path $Build 'java'
$PkgDir = Join-Path $JavaDir ($Package -replace '\.', '\')
Remove-Item $JavaDir -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $PkgDir, (Join-Path $JavaDir 'quad_native') | Out-Null
$act = (Get-Content (Join-Path $MqJava 'MainActivity.java') -Raw) `
    -replace 'TARGET_PACKAGE_NAME', $Package -replace 'LIBRARY_NAME', $LibName
# A desk panel must stay lit: miniquad's activity lets the screen time out.
$create = 'super.onCreate(savedInstanceState);'
if (-not $act.Contains($create)) { throw "miniquad's MainActivity changed: '$create' not found" }
$act = $act.Replace($create, "$create getWindow().addFlags(android.view.WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);")
# Phone audio (android\java\Voice.java): called from Rust, needs the permission callback.
# App updates (android\java\Engine.java): it loads the newest program instead of the static block.
$load = "System.loadLibrary(`"$LibName`");"
if (-not $act.Contains($load)) { throw "miniquad's MainActivity changed: '$load' not found" }
$act = $act.Replace($load, '')
$pause = 'QuadNative.activityOnPause();'
if (-not $act.Contains($pause)) { throw "miniquad's MainActivity changed: '$pause' not found" }
$act = $act.Replace($pause, "$pause Engine.paused();")
$body = '//% MAIN_ACTIVITY_BODY'
if (-not $act.Contains($body)) { throw "miniquad's MainActivity changed: '$body' not found" }
$act = $act.Replace($body, @'
    @Override
    protected void attachBaseContext(Context base) {
        super.attachBaseContext(base);
        Engine.load(base);
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        Engine.result(this, intent);
    }

    public void restartEngine() {
        Engine.restart(this);
    }

    public void installPackage(String path) {
        Engine.install(this, path);
    }

    public byte[] phoneApps() {
        return Apps.list(this);
    }

    public byte[] appIcon(String name) {
        return Apps.icon(this, name);
    }

    public void openApp(String name) {
        Apps.open(this, name);
    }

    private int voiceFlags;

    public void voice(final int flags) {
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                voiceFlags = flags;
                Voice.set(MainActivity.this, flags);
            }
        });
    }

    @Override
    public void onRequestPermissionsResult(int request, String[] names, int[] results) {
        Voice.permissionResult(this, request, results, voiceFlags);
    }
'@)
$destroy = 'super.onDestroy();'
if (-not $act.Contains($destroy)) { throw "miniquad's MainActivity changed: '$destroy' not found" }
$act = $act.Replace($destroy, "$destroy Voice.set(this, 0);")
Copy-Item (Join-Path $Android 'java\*.java') $PkgDir
[IO.File]::WriteAllText((Join-Path $PkgDir 'MainActivity.java'), $act, (New-Object Text.UTF8Encoding $false))
Copy-Item (Join-Path $MqJava 'QuadNative.java') (Join-Path $JavaDir 'quad_native\QuadNative.java')

Step 'javac + d8'
$Classes = Join-Path $Build 'classes'
$Dex = Join-Path $Build 'dex'
Remove-Item $Classes, $Dex -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $Classes, $Dex | Out-Null
$sources = Get-ChildItem $JavaDir -Recurse -Filter *.java | ForEach-Object { $_.FullName }
Run (Join-Path $Javac 'javac.exe') (@('--release', '8', '-Xlint:-options', '-cp', $AndroidJar, '-d', $Classes) + $sources)
$classFiles = Get-ChildItem $Classes -Recurse -Filter *.class | ForEach-Object { $_.FullName }
Run (Join-Path $BT 'd8.bat') (@('--min-api', "$Platform", '--lib', $AndroidJar, '--output', $Dex) + $classFiles)

# ---- 3. APK: manifest (aapt2) + dex + native lib ---------------------------
Step 'aapt2 compile + link'
$Res = Join-Path $Build 'res.zip'
Remove-Item $Res -Force -ErrorAction SilentlyContinue
Run (Join-Path $BT 'aapt2.exe') @('compile', '--dir', (Join-Path $Android 'res'), '-o', $Res)
$Base = Join-Path $Build 'base.apk'
Remove-Item $Base -Force -ErrorAction SilentlyContinue
Run (Join-Path $BT 'aapt2.exe') @('link', '-o', $Base, '--manifest', (Join-Path $Android 'AndroidManifest.xml'),
    '-I', $AndroidJar, '--min-sdk-version', "$Platform", '--target-sdk-version', "$TargetSdk", $Res)

Step 'add classes.dex and native library'
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [IO.Compression.ZipFile]::Open($Base, 'Update')
try {
    [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, (Join-Path $Dex 'classes.dex'), 'classes.dex')
    [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $So, "lib/$Abi/lib$LibName.so")
} finally { $zip.Dispose() }

# ---- 4. align + sign with the debug keystore -------------------------------
Step 'zipalign + apksigner'
$Aligned = Join-Path $Build 'aligned.apk'
Remove-Item $Aligned -Force -ErrorAction SilentlyContinue
Run (Join-Path $BT 'zipalign.exe') @('-p', '-f', '4', $Base, $Aligned)

$Keystore = Join-Path $env:USERPROFILE '.android\debug.keystore'
if (-not (Test-Path $Keystore)) {
    $Keystore = Join-Path $Build 'debug.keystore'
    if (-not (Test-Path $Keystore)) {
        Step 'creating a debug keystore inside android\build'
        Run (Join-Path $Javac 'keytool.exe') @('-genkeypair', '-keystore', $Keystore, '-storepass', 'android', '-keypass', 'android',
            '-alias', 'androiddebugkey', '-keyalg', 'RSA', '-keysize', '2048', '-validity', '10000',
            '-dname', 'CN=Android Debug,O=Android,C=US')
    }
}
$Apk = Join-Path $Build "rustbox-phone-$Abi.apk"
Remove-Item $Apk -Force -ErrorAction SilentlyContinue
$apksigner = Join-Path $BT 'lib\apksigner.jar'
Run (Join-Path $Javac 'java.exe') @('-jar', $apksigner, 'sign', '--ks', $Keystore, '--ks-pass', 'pass:android',
    '--key-pass', 'pass:android', '--ks-key-alias', 'androiddebugkey', '--out', $Apk, $Aligned)
Run (Join-Path $Javac 'java.exe') @('-jar', $apksigner, 'verify', '--verbose', $Apk)

Write-Host ''
Write-Host "APK: $Apk ($([math]::Round((Get-Item $Apk).Length / 1MB, 1)) MB)" -ForegroundColor Green

if ($Profile -eq 'release' -and $Abi -eq 'arm64-v8a') {
    Step 'hand over to the agent (Wi-Fi updates)'
    # the shell inside this APK, and the oldest one the library runs in
    $apkShell = [int][regex]::Match((Get-Content (Join-Path $Android 'java\Engine.java') -Raw), 'int SHELL = (\d+);').Groups[1].Value
    if ($apkShell -lt 1) { throw 'SHELL not found in Engine.java' }
    $needs = Join-Path $Root 'crates\phone\src\core\engine.rs'
    $shell = [int][regex]::Match((Get-Content $needs -Raw), 'NEEDS_SHELL: u32 = (\d+);').Groups[1].Value
    if ($shell -lt 1 -or $shell -gt $apkShell) { throw 'NEEDS_SHELL in engine.rs does not match Engine.java' }
    $offer = [ordered]@{
        abi = $Abi; shell = $shell; apk_shell = $apkShell
        lib_sha256 = (Get-FileHash $So -Algorithm SHA256).Hash.ToLower(); lib_size = (Get-Item $So).Length
        apk_sha256 = (Get-FileHash $Apk -Algorithm SHA256).Hash.ToLower(); apk_size = (Get-Item $Apk).Length
    } | ConvertTo-Json
    foreach ($p in 'release', 'debug') {
        $out = Join-Path $Root "target\$p\phone"
        New-Item -ItemType Directory -Force $out | Out-Null
        Copy-Item $So (Join-Path $out "lib$LibName.so") -Force
        Copy-Item $Apk (Join-Path $out 'rustbox-phone.apk') -Force
        # last: the agent looks at this file
        [IO.File]::WriteAllText((Join-Path $out 'phone.json'), $offer, (New-Object Text.UTF8Encoding $false))
    }
}

if ($Install) {
    Step 'adb install'
    Run (Join-Path $Sdk 'platform-tools\adb.exe') @('install', '-r', $Apk)
}
