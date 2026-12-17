// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

#pragma once

#include "ThreadedFileReader.h"

struct PCSX2RsChd;

/// CHD reader backed by the Rust implementation in rust/pcsx2-rs/src/disc/chd.rs.
/// Linux only; used instead of ChdFileReader when built with PCSX2_RUST_DISC,
/// unless the environment variable PCSX2_RUST_CHD is set to 0.
class RustChdFileReader final : public ThreadedFileReader
{
	DeclareNoncopyableObject(RustChdFileReader);

public:
	RustChdFileReader();
	~RustChdFileReader() override;

	bool Open2(std::string filename, Error* error) override;
	bool Precache2(ProgressCallback* progress, Error* error) override;
	Chunk ChunkForOffset(u64 offset) override;
	int ReadChunk(void* dst, s64 chunkID) override;
	void Close2() override;
	u32 GetBlockCount() const override;

	/// False when PCSX2_RUST_CHD=0 asks for the libchdr reader.
	static bool IsEnabled();

private:
	PCSX2RsChd* m_chd = nullptr;
	u32 m_hunkSize = 0;
	u64 m_totalSize = 0;
};
