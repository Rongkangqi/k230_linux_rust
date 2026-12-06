param(
    [Parameter(Mandatory = $true)][string]$Image,
    [Parameter(Mandatory = $true)][string]$Port,
    [switch]$Write
)

$ErrorActionPreference = 'Stop'
$endpoint = 'http://127.0.0.1:8766/mcp'
if (-not $env:LYNX_MCP_TOKEN) { throw 'Set LYNX_MCP_TOKEN for this PowerShell session.' }
$headers = @{
    Authorization = "Bearer $env:LYNX_MCP_TOKEN"
    Accept = 'application/json, text/event-stream'
}
$rpcId = 0
function Send-Rpc([string]$Method, [hashtable]$Params, [bool]$Notification = $false) {
    $request = @{ jsonrpc = '2.0'; method = $Method }
    if ($Params) { $request.params = $Params }
    if (-not $Notification) { $request.id = ++$script:rpcId }
    $bytes = [Text.Encoding]::UTF8.GetBytes(($request | ConvertTo-Json -Depth 16 -Compress))
    $argsForHttp = @{
        Uri = $endpoint; Method = 'Post'; Headers = $headers
        ContentType = 'application/json'; Body = $bytes
        UseBasicParsing = $true; TimeoutSec = 30
    }
    $response = Invoke-WebRequest @argsForHttp
    if ($response.Headers['Mcp-Session-Id']) {
        $headers['Mcp-Session-Id'] = [string]$response.Headers['Mcp-Session-Id']
    }
    if ($Notification) { return }
    $line = ($response.Content -split '\r?\n' | Where-Object { $_.StartsWith('data: {') } |
        Select-Object -Last 1)
    $value = if ($line) { $line.Substring(6) | ConvertFrom-Json } else { $response.Content | ConvertFrom-Json }
    if ($value.error) { throw ($value.error | ConvertTo-Json -Compress) }
    if ($value.id -ne $request.id) { throw 'Mismatched JSON-RPC response ID.' }
    $value.result
}

function Invoke-LynxTool([string]$Name, [hashtable]$ToolArgs) {
    $result = Send-Rpc 'tools/call' @{ name = $Name; arguments = $ToolArgs }
    if ($result.isError) { throw ($result.content | ConvertTo-Json -Compress) }
    $text = ($result.content | Where-Object type -eq 'text' | Select-Object -First 1).text
    try { return ($text | ConvertFrom-Json -ErrorAction Stop) } catch { return $text }
}

$file = Get-Item -LiteralPath $Image
if ($file.PSIsContainer -or $file.Extension -ne '.img' -or $file.Length -lt 512) {
    throw 'Select an uncompressed SDK system .img file.'
}
$fileHeader = [byte[]]::new(512)
$stream = $file.OpenRead()
try { $read = $stream.Read($fileHeader, 0, $fileHeader.Length) } finally { $stream.Dispose() }
if ($read -ne 512 -or $fileHeader[510] -ne 0x55 -or $fileHeader[511] -ne 0xaa) {
    throw 'SDK disk image MBR signature was not found.'
}

$initialize = Send-Rpc 'initialize' @{
    protocolVersion = '2025-03-26'
    capabilities = @{}
    clientInfo = @{ name = 'k230-linux-image'; version = '1' }
}
$headers['MCP-Protocol-Version'] = $initialize.protocolVersion
Send-Rpc 'notifications/initialized' @{} $true
$ports = Invoke-LynxTool 'lynx_ports' @{}
$entry = $ports.ports.PSObject.Properties[$Port].Value
$product = @($ports.products | Where-Object name -eq $entry.selected)
if (-not $entry.enabled -or -not $entry.agentFlash -or $product.Count -ne 1 -or
    $product[0].backend -ne 'k230' -or $product[0].medium -ne 'eMMC') {
    throw 'Selected port does not have an enabled, authorized K230 eMMC recipe.'
}
$detect = Invoke-LynxTool 'lynx_detect' @{ port = $Port }
if ($detect.matches -ne 1) { throw "Expected a unique K230 target at $Port." }
$sha = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
Write-Host "$Port / $($entry.selected)"
Write-Host "$($file.FullName) SHA-256 $sha"
if (-not $Write) { return }

$job = Invoke-LynxTool 'lynx_flash' @{ port = $Port; image = $file.FullName }
$id = if ($job -is [string]) { $job } elseif ($job.id) { $job.id } else { $job.jobId }
if (-not $id) { throw 'No LYNX job ID was returned.' }
Write-Host "LYNX job $id"
do {
    Start-Sleep -Seconds 5
    $info = Invoke-LynxTool 'lynx_job' @{ id = $id }
} until ($info.status -in @('success', 'failed', 'cancelled') -or $info.finished)
$info | ConvertTo-Json -Depth 12
if ($info.status -ne 'success') { throw "Flash job $id ended with $($info.status)." }
$jobSha = if ($info.sha) { $info.sha } else { $info.sha256 }
if (-not $jobSha -or $jobSha -ne $sha) { throw "Flash audit SHA-256 differs from $sha." }
