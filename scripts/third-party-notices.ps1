<#
.SYNOPSIS
  Writes installer\third-party\rust-crates.txt: every Rust crate compiled into atomacode
  (normal dependencies, all target platforms), with its licence and the licence files it
  ships. Identical licence texts are written once and referred to after that.

.DESCRIPTION
  Run it after a dependency changes and commit the result; the installers ship every .txt
  in installer\third-party. Needs cargo. Runs in Windows PowerShell 5.1 and PowerShell 7.

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File scripts\third-party-notices.ps1
#>
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    $lines = cargo tree -p atomacode -e normal --target all --prefix none -f '{p}'
    if ($LASTEXITCODE -ne 0) { throw 'cargo tree failed' }
    $meta = cargo metadata --format-version 1 | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0) { throw 'cargo metadata failed' }
} finally {
    Pop-Location
}
# "name v1.2.3", "name v1.2.3 (*)" or "name v1.2.3 (C:\path)" for path crates.
$wanted = $lines | ForEach-Object {
    if ($_ -match '^(\S+) v(\S+)') { "$($Matches[1]) $($Matches[2])" }
} | Sort-Object -Unique
$byKey = @{}
foreach ($p in $meta.packages) { $byKey["$($p.name) $($p.version)"] = $p }

$out = New-Object System.Text.StringBuilder
[void]$out.AppendLine('Third-party Rust crates in Atoma Code')
[void]$out.AppendLine('=====================================')
[void]$out.AppendLine('')
[void]$out.AppendLine('Each crate below is compiled into the atomacode program. Its licence is as its')
[void]$out.AppendLine('author declared it; the licence files it ships follow. A text already given')
[void]$out.AppendLine('above is named instead of repeated.')
[void]$out.AppendLine('')
$seen = @{}
$std = @{}
$count = 0
# Copyright lines of crates that ship no licence file but state one elsewhere. Without
# this, such a crate's notice would name its licence and no author.
$notes = @{
    'irosashi' = @(
        'Copyright (c) 2026 FrostyBee (from its README.md).',
        'It is a port of vscode-textmate (https://github.com/microsoft/vscode-textmate),',
        'Copyright (c) Microsoft Corporation, under the MIT licence.'
    )
}
foreach ($key in $wanted) {
    $p = $byKey[$key]
    if (-not $p -or $p.name -eq 'atomacode') { continue }
    $count++
    $license = if ($p.license) { $p.license } elseif ($p.license_file) { "see $($p.license_file)" } else { 'not declared' }
    [void]$out.AppendLine(('-' * 78))
    [void]$out.AppendLine("$($p.name) $($p.version)  ($license)")
    if ($p.repository) { [void]$out.AppendLine($p.repository) }
    foreach ($note in $notes[$p.name]) { [void]$out.AppendLine($note) }
    $dir = Split-Path -Parent $p.manifest_path
    $files = Get-ChildItem -LiteralPath $dir -File | Where-Object { $_.Name -match '^(LICEN[CS]E|COPYING|NOTICE|UNLICENSE)' } | Sort-Object Name
    if (-not $files) {
        # The licence lives only in the crate's repository: the standard text is named once
        # the whole list is known (it may come from a crate further down).
        [void]$out.AppendLine('')
        [void]$out.AppendLine("@@STD@@$license@@")
    }
    foreach ($f in $files) {
        $text = (Get-Content -LiteralPath $f.FullName -Raw -Encoding utf8).Trim()
        $sha = [System.BitConverter]::ToString(
            [System.Security.Cryptography.SHA256]::Create().ComputeHash([System.Text.Encoding]::UTF8.GetBytes($text))
        )
        [void]$out.AppendLine('')
        if ($seen.ContainsKey($sha)) {
            [void]$out.AppendLine("$($f.Name): the same text as $($seen[$sha]).")
        } else {
            $seen[$sha] = "$($f.Name) of $($p.name) $($p.version)"
            [void]$out.AppendLine("$($f.Name):")
            [void]$out.AppendLine($text)
        }
        # The first full text of each common licence, for crates that ship none.
        $kind = switch -Regex ($f.Name) {
            'APACHE' { 'Apache-2.0' } 'MIT' { 'MIT' } 'ZLIB' { 'Zlib' } 'BSD' { 'BSD-3-Clause' }
            'UNLICENSE' { 'Unlicense' } 'UNICODE' { 'Unicode-3.0' } default { $null }
        }
        if ($kind -and -not $std.ContainsKey($kind)) { $std[$kind] = $seen[$sha] }
    }
    [void]$out.AppendLine('')
}
$text = [regex]::Replace($out.ToString(), '@@STD@@(.*?)@@', {
    param($m)
    $refs = @()
    foreach ($id in 'Apache-2.0', 'MIT', 'Zlib', 'BSD-3-Clause', 'Unlicense', 'Unicode-3.0') {
        if ($m.Groups[1].Value -match [regex]::Escape($id) -and $std.ContainsKey($id)) { $refs += "$id as in $($std[$id])" }
    }
    if ($refs) { "The package ships no licence file. Its licence text: $($refs -join '; ')." }
    elseif ($m.Groups[1].Value -match 'BSL-1\.0') {
        'The package ships no licence file. The Boost Software License 1.0 asks for no notice in machine-executable code; its text is at https://www.boost.org/LICENSE_1_0.txt.'
    }
    else { 'The package ships no licence file; see its repository.' }
})
$dest = Join-Path $root 'installer\third-party\rust-crates.txt'
[System.IO.File]::WriteAllText($dest, $text.Replace("`r`n", "`n"), (New-Object System.Text.UTF8Encoding $false))
Write-Host "wrote $dest ($count crates, $($seen.Count) distinct licence texts)"

# The grammars compiled into AtomaCode (ide\atomacode\builtin, ADR 0020): their notices, from
# the licence files kept next to them. builtin\README.md says where each file comes from.
$builtin = Join-Path $root 'ide\atomacode\builtin'
$sections = @(
    @('The language extensions of VS Code',
      'The grammars and language configurations for JSON, Markdown, YAML, Python, JavaScript, TypeScript, Rust, Go, C, C++, C#, Java, HTML, CSS and shell scripts are files of the VS Code extensions vscode.json, vscode.markdown, vscode.yaml, vscode.python, vscode.javascript, vscode.typescript, vscode.rust, vscode.go, vscode.cpp, vscode.csharp, vscode.java, vscode.html, vscode.css and vscode.shellscript, version 1.95.3 (https://github.com/microsoft/vscode). Each grammar also has the notice of where VS Code took it from, below.',
      'LICENSE-vscode.txt'),
    @('Markdown: markdown.tmbundle',
      'The Markdown grammar (https://github.com/microsoft/vscode-markdown-tm-grammar) builds on https://github.com/textmate/markdown.tmbundle.',
      'markdown\LICENSE-markdown.tmbundle.txt'),
    @('YAML: yaml.tmbundle',
      'The YAML grammar is converted from https://github.com/textmate/yaml.tmbundle.',
      'yaml\LICENSE-yaml.tmbundle.txt'),
    @('TOML',
      'The grammar and language configuration for TOML are files of Even Better TOML, version 0.21.2 (https://github.com/tamasfe/taplo).',
      'toml\LICENSE.md'),
    @('Python: MagicPython',
      'The Python grammars are from https://github.com/MagicStack/MagicPython at commit 7d0f2b22.',
      'python\LICENSE-MagicPython.txt'),
    @('JavaScript and TypeScript: TypeScript-TmLanguage',
      'The JavaScript and TypeScript grammars are derived from https://github.com/microsoft/TypeScript-TmLanguage at commits 3133e3d9 and b80b7509.',
      'typescript\LICENSE-TypeScript-TmLanguage.txt'),
    @('Rust: rust-syntax',
      'The Rust grammar is from https://github.com/dustypomerleau/rust-syntax at commit e90d3dbd.',
      'rust\LICENSE-rust-syntax.txt'),
    @('Go: go-syntax',
      'The Go grammar is from https://github.com/worlpaker/go-syntax at commit ce0d1d19, which was derived from https://github.com/jeff-hykin/better-go-syntax.',
      'go\LICENSE-go-syntax.txt'),
    @('C and C++: better-cpp-syntax',
      'The C++ grammars are from https://github.com/jeff-hykin/better-cpp-syntax at commit f1d127a8. They were derived from https://github.com/atom/language-c, which was converted from https://github.com/textmate/c.tmbundle.',
      'cpp\LICENSE-better-cpp-syntax.txt'),
    @('C: better-c-syntax',
      'The C grammar is from https://github.com/jeff-hykin/better-c-syntax at commit 34712a61.',
      'cpp\LICENSE-better-c-syntax.txt'),
    @('C and C++: c.tmbundle',
      'The C and C++ grammars build on https://github.com/textmate/c.tmbundle at commit 60daf83b.',
      'cpp\LICENSE-c.tmbundle.txt'),
    @('CUDA C++: cuda-cpp-grammar',
      'The CUDA C++ grammar is from https://github.com/NVIDIA/cuda-cpp-grammar at commit 81e88eae.',
      'cpp\LICENSE-cuda-cpp-grammar.txt'),
    @('C#: csharp-tmLanguage',
      'The C# grammar is from https://github.com/dotnet/csharp-tmLanguage at commit d63e2661.',
      'csharp\LICENSE-csharp-tmLanguage.txt'),
    @('Java: language-java',
      'The Java grammar is from https://github.com/redhat-developer/vscode-java at commit f09b712f, and was derived from https://github.com/atom/language-java.',
      'java\LICENSE-language-java.txt'),
    @('HTML: html.tmbundle',
      'The HTML grammars are from https://github.com/textmate/html.tmbundle at commit 0c3d5ee5.',
      'html\LICENSE-html.tmbundle.txt'),
    @('CSS: vscode-css',
      'The CSS grammar is from https://github.com/microsoft/vscode-css at commit c216f777. It was derived from https://github.com/atom/language-css, which was converted from https://github.com/textmate/css.tmbundle.',
      'css\LICENSE-vscode-css.txt'),
    @('Shell scripts: better-shell-syntax',
      'The shell grammar is from https://github.com/jeff-hykin/better-shell-syntax at commit 35020b0b.',
      'shellscript\LICENSE-better-shell-syntax.txt')
)
$g = New-Object System.Text.StringBuilder
[void]$g.AppendLine('Third-party grammars in Atoma Code')
[void]$g.AppendLine('==================================')
[void]$g.AppendLine('')
[void]$g.AppendLine('Atoma Code colours JSON, Markdown, YAML, TOML, Python, JavaScript, TypeScript, Rust,')
[void]$g.AppendLine('Go, C, C++, C#, Java, HTML, CSS and shell-script files with the grammars below,')
[void]$g.AppendLine('which are compiled into the atomacode program unchanged.')
[void]$g.AppendLine('')
foreach ($s in $sections) {
    [void]$g.AppendLine(('-' * 78))
    [void]$g.AppendLine($s[0])
    [void]$g.AppendLine($s[1])
    [void]$g.AppendLine('')
    [void]$g.AppendLine((Get-Content -LiteralPath (Join-Path $builtin $s[2]) -Raw -Encoding utf8).Trim())
    [void]$g.AppendLine('')
}
$dest = Join-Path $root 'installer\third-party\grammars.txt'
[System.IO.File]::WriteAllText($dest, $g.ToString().Replace("`r`n", "`n"), (New-Object System.Text.UTF8Encoding $false))
Write-Host "wrote $dest ($($sections.Count) notices)"
