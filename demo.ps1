param([switch]$Open)
$ErrorActionPreference='Stop'
$root=Join-Path ([IO.Path]::GetTempPath()) ('FileDNA-Synthetic-'+[Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $root | Out-Null
$a=[byte[]]::new(262144)
$rng=[Random]::new(42)
$rng.NextBytes($a)
$b=[byte[]]::new($a.Length+8192)
[Array]::Copy($a,$b,$a.Length)
foreach($r in @(@(4096,256),@(28672,1500),@(65500,2100),@(92500,550),@(131072,16384),@(199680,3000),@(239000,900))){
  for($i=$r[0];$i -lt ($r[0]+$r[1]);$i++){ $b[$i]=[byte]($b[$i] -bxor 91) }
}
for($i=$a.Length;$i -lt $b.Length;$i++){$b[$i]=[byte]($i%251)}
[IO.File]::WriteAllBytes((Join-Path $root 'original.bin'),$a)
[IO.File]::WriteAllBytes((Join-Path $root 'candidate.bin'),$b)
$out=Join-Path ([IO.Path]::GetTempPath()) ('FileDNA-Synthetic-Report-'+[Guid]::NewGuid().ToString('N')+'.html')
$exe=Join-Path $PSScriptRoot 'target\release\filedna.exe'
if(!(Test-Path -LiteralPath $exe)){throw 'Build release executable first.'}
try{
 if($Open){& $exe (Join-Path $root 'original.bin') (Join-Path $root 'candidate.bin') --output $out}
 else{& $exe (Join-Path $root 'original.bin') (Join-Path $root 'candidate.bin') --output $out --no-open}
 if($LASTEXITCODE -ne 0){throw 'FileDNA comparison failed'}
 Write-Output "DEMO_REPORT=$out"
}finally{
 $absolute=(Resolve-Path -LiteralPath $root).Path
 $expected=Join-Path ([IO.Path]::GetTempPath()) 'FileDNA-Synthetic-'
 if(-not $absolute.StartsWith($expected,[StringComparison]::OrdinalIgnoreCase)){throw 'Unexpected fixture path'}
 Remove-Item -LiteralPath $absolute -Recurse -Force
}
