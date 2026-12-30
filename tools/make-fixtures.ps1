$ErrorActionPreference = "Stop"
$outDir = Join-Path $PSScriptRoot "..\fixtures"
New-Item -ItemType Directory -Force $outDir | Out-Null

function Run-Ffmpeg([string[]]$FfmpegArgs) {
    & ffmpeg -hide_banner -loglevel error -y @FfmpegArgs
    if ($LASTEXITCODE -ne 0) { throw "ffmpeg failed with exit code $LASTEXITCODE" }
}

# 16-bit/44.1kHz and 24-bit/96kHz FLAC
Run-Ffmpeg @("-f","lavfi","-i","sine=frequency=440:sample_rate=44100:duration=2","-ac","2","-sample_fmt","s16",(Join-Path $outDir "sine_16_44.flac"))
Run-Ffmpeg @("-f","lavfi","-i","sine=frequency=440:sample_rate=96000:duration=2","-ac","2","-sample_fmt","s32",(Join-Path $outDir "sine_24_96.flac"))

# ALAC / AAC / MP3 / WAV / Ogg Vorbis / Ogg Opus / WebM Opus
Run-Ffmpeg @("-f","lavfi","-i","sine=frequency=440:sample_rate=44100:duration=2","-ac","2","-c:a","alac",(Join-Path $outDir "sine_alac.m4a"))
Run-Ffmpeg @("-f","lavfi","-i","sine=frequency=440:sample_rate=44100:duration=2","-ac","2","-c:a","aac","-b:a","256k",(Join-Path $outDir "sine_aac.m4a"))
Run-Ffmpeg @("-f","lavfi","-i","sine=frequency=440:sample_rate=44100:duration=2","-ac","2","-c:a","libmp3lame","-b:a","320k",(Join-Path $outDir "sine.mp3"))
Run-Ffmpeg @("-f","lavfi","-i","sine=frequency=440:sample_rate=44100:duration=2","-ac","2","-c:a","pcm_s16le",(Join-Path $outDir "sine.wav"))
Run-Ffmpeg @("-f","lavfi","-i","sine=frequency=440:sample_rate=48000:duration=2","-ac","2","-c:a","libvorbis","-q:a","6",(Join-Path $outDir "sine.ogg"))
Run-Ffmpeg @("-f","lavfi","-i","sine=frequency=440:sample_rate=48000:duration=2","-ac","2","-c:a","libopus","-b:a","160k",(Join-Path $outDir "sine.opus"))
Run-Ffmpeg @("-f","lavfi","-i","sine=frequency=440:sample_rate=48000:duration=2","-ac","2","-c:a","libopus","-b:a","160k","-f","webm",(Join-Path $outDir "sine.webm"))

# Split continuous 4s sine into two 2s gapless FLAC halves
$full = Join-Path $outDir "_gapless_full.wav"
Run-Ffmpeg @("-f","lavfi","-i","sine=frequency=440:sample_rate=48000:duration=4","-ac","2","-c:a","pcm_s16le",$full)
Run-Ffmpeg @("-i",$full,"-t","2","-c:a","flac",(Join-Path $outDir "gapless_part1.flac"))
Run-Ffmpeg @("-i",$full,"-ss","2","-t","2","-c:a","flac",(Join-Path $outDir "gapless_part2.flac"))
Remove-Item -Force $full

Write-Host "Generated fixtures in $outDir"
