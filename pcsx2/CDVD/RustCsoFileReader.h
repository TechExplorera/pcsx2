// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

#pragma once

#include "ThreadedFileReader.h"

struct PCSX2RsCso;

/// CSO (v1, v2) and ZSO reader backed by the Rust implementation in rust/pcsx2-rs/src/disc.
/// Linux only; used instead of CsoFileReader when built with PCSX2_RUST_DISC.
class RustCsoFileReader final : public ThreadedFileReader
{
	DeclareNoncopyableObject(RustCsoFileReader);

public:
	RustCsoFileReader();
	~RustCsoFileReader() override;

	bool Open2(std::string filename, Error* error) override;
	bool Precache2(ProgressCallback* progress, Error* error) override;
	Chunk ChunkForOffset(u64 offset) override;
	int ReadChunk(void* dst, s64 chunkID) override;
	void Close2() override;
	u32 GetBlockCount() const override;

private:
	PCSX2RsCso* m_cso = nullptr;
	u32 m_frameSize = 0;
	u64 m_totalSize = 0;
};
