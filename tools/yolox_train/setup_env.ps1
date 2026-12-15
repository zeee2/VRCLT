$ErrorActionPreference = 'Stop'
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$VenvDir = Join-Path $RepoRoot '.venv-yolox'
$VenvPy = Join-Path $VenvDir 'Scripts\python.exe'
$YoloxSrc = Join-Path $RepoRoot '.yolox-src'
$WeightsDir = Join-Path $PSScriptRoot 'weights'
$WeightsDownloads = @(
    @{ Name = 'yolox_tiny.pth'; Url = 'https://github.com/Megvii-BaseDetection/YOLOX/releases/download/0.1.1rc0/yolox_tiny.pth' },
    @{ Name = 'yolox_nano.pth'; Url = 'https://github.com/Megvii-BaseDetection/YOLOX/releases/download/0.1.1rc0/yolox_nano.pth' }
)

Write-Host "[1/5] Preparing Python 3.12 virtual environment at $VenvDir"
if (-not (Test-Path $VenvPy)) {
    $uv = Get-Command uv -ErrorAction SilentlyContinue
    if ($uv) {
        & $uv.Source venv --python 3.12 $VenvDir
    } else {
        $py312 = Join-Path $env:LOCALAPPDATA 'Programs\Python\Python312\python.exe'
        if (-not (Test-Path $py312)) {
            throw "Python 3.12 not found at $py312 and uv not available."
        }
        & $py312 -m venv $VenvDir
    }
}

Write-Host "[2/5] Installing PyTorch CUDA 12.8 + YOLOX dependencies"
$reqFile = Join-Path $PSScriptRoot 'requirements.txt'
$uv = Get-Command uv -ErrorAction SilentlyContinue
if ($uv) {
    & $uv.Source pip install --python $VenvPy -r $reqFile
} else {
    & $VenvPy -m pip install --upgrade pip
    & $VenvPy -m pip install -r $reqFile
}

Write-Host "[3/5] Installing optional ONNX simplifier (onnxslim / onnxsim)"
foreach ($pkg in @('onnxslim', 'onnxsim')) {
    try {
        if ($uv) {
            & $uv.Source pip install --python $VenvPy $pkg 2>$null
        } else {
            & $VenvPy -m pip install $pkg 2>$null
        }
        if ($LASTEXITCODE -eq 0) {
            Write-Host "  Installed $pkg"
            break
        }
    } catch {
        # Optional dependency; continue if binary wheel is unavailable on this Python/OS.
    }
}

Write-Host "[4/5] Cloning official Megvii YOLOX (Apache-2.0) to $YoloxSrc"
if (-not (Test-Path (Join-Path $YoloxSrc 'yolox\__init__.py'))) {
    if (Test-Path $YoloxSrc) { Remove-Item $YoloxSrc -Recurse -Force }
    git clone --depth 1 https://github.com/Megvii-BaseDetection/YOLOX.git $YoloxSrc
}

Write-Host "[5/5] Downloading Apache-2.0 COCO yolox_tiny.pth & yolox_nano.pth weights"
New-Item -ItemType Directory -Force -Path $WeightsDir | Out-Null
foreach ($w in $WeightsDownloads) {
    $dest = Join-Path $WeightsDir $w.Name
    if (-not (Test-Path $dest)) {
        Invoke-WebRequest -Uri $w.Url -OutFile $dest -UseBasicParsing
    }
}

Write-Host "===== Verifying GPU & Environment ====="
& $VenvPy -X utf8 -c "import torch, onnx, onnxruntime as ort; print('Python:', torch.__version__, 'CUDA:', torch.cuda.is_available(), torch.cuda.get_device_name(0) if torch.cuda.is_available() else 'CPU', '| ONNX:', onnx.__version__, '| ORT:', ort.__version__)"
