# Descarga los modelos de OCR de ocrs (~12 MB) a tools\ocr\modelos\ o a la carpeta indicada:
#   powershell -ExecutionPolicy Bypass -File tools\ocr\obtener.ps1 [carpeta]
# Modelos de Robert Knight (https://huggingface.co/robertknight/ocrs), licencia CC-BY-SA 4.0.
param([string]$Dir = (Join-Path $PSScriptRoot "modelos"))
$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Force -Path $Dir | Out-Null
$Base = "https://ocrs-models.s3-accelerate.amazonaws.com"
$HF = "https://huggingface.co/robertknight/ocrs/resolve/main"
$Modelos = @(
  @{ Nombre = "text-detection"; Sha = "a917b23dbd9524b465df7e922641b3ff2981623df4ded5a0234004ef2fee7cfe"; Hf = "text-detection-ssfbcj81.onnx" },
  @{ Nombre = "text-recognition"; Sha = "86c145c2edb96c8caed5b1ebb8f44d706408922211451c309c625157dd6061c5"; Hf = "text-rec-checkpoint-s52qdbqt.onnx" }
)
foreach ($m in $Modelos) {
  $f = Join-Path $Dir ($m.Nombre + ".onnx")
  if ((Test-Path $f) -and ((Get-FileHash $f -Algorithm SHA256).Hash.ToLower() -eq $m.Sha)) { Write-Host "ya está: $f"; continue }
  try { Invoke-WebRequest -Uri "$Base/$($m.Nombre).onnx" -OutFile "$f.tmp" -UseBasicParsing }
  catch { Invoke-WebRequest -Uri "$HF/$($m.Hf)" -OutFile "$f.tmp" -UseBasicParsing }
  if ((Get-FileHash "$f.tmp" -Algorithm SHA256).Hash.ToLower() -ne $m.Sha) { Write-Warning "La suma SHA-256 de $($m.Nombre) no coincide con la conocida (¿modelo nuevo?)." }
  Move-Item -Force "$f.tmp" $f
  Write-Host "listo: $f"
}
Write-Host "Modelos en $Dir (o póngalos donde diga UCX_OCR_MODELOS, o junto al ejecutable)."
