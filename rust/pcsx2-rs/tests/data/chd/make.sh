#!/bin/sh
# Rebuilds the CHD fixtures with MAME's chdman (tested with 0.264).
# Run in a directory holding the sources written by:
#   PCSX2RS_CHD_SRC_DIR=$PWD cargo test write_fixture_sources -- --ignored
# then copy the *.chd files here. All data is synthetic.
set -e
cat > cd1.cue <<'CUE'
FILE "cd1.bin" BINARY
  TRACK 01 MODE2/2352
    INDEX 01 00:00:00
CUE
cat > cd2.cue <<'CUE'
FILE "cd2.bin" BINARY
  TRACK 01 MODE2/2352
    INDEX 01 00:00:00
  TRACK 02 AUDIO
    PREGAP 00:02:00
    INDEX 01 00:01:45
CUE
chdman createdvd -f -i dvd.iso -o dvd_lzma.chd
chdman createdvd -f -i dvd.iso -o dvd_zlib.chd -c zlib
chdman createdvd -f -i dvd.iso -o dvd_zstd.chd -c zstd
chdman createdvd -f -i dvd.iso -o dvd_none.chd -c none
chdman createdvd -f -i dvd.iso -o dvd_hs8k.chd -hs 8192 -c lzma,huff
chdman createdvd -f -i dvd_child.iso -o dvd_child.chd -op dvd_lzma.chd
chdman createcd -f -i cd1.cue -o cd_default.chd
chdman createcd -f -i cd1.cue -o cd_zstd.chd -c cdzs,cdzl
chdman createcd -f -i cd2.cue -o cd_2track.chd
