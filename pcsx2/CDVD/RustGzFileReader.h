// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

#pragma once

#include "ThreadedFileReader.h"

struct PCSX2RsGz;

/// Gzip image reader backed by rust/pcsx2-rs/src/disc/gz.rs. Uses the same access index files
/// as GzippedFileReader. Linux only; used instead of it when built with PCSX2_RUST_DISC,
/// unless the environment variable PCSX2_RUST_GZ is set to 0.
class RustGzFileReader final : public ThreadedFileReader
{
	DeclareNoncopyableObject(RustGzFileReader);

public:
	RustGzFileReader();
	~RustGzFileReader() override;

	bool Open2(std::string filename, Error* error) override;
	Chunk ChunkForOffset(u64 offset) override;
	int ReadChunk(void* dst, s64 chunkID) override;
	void Close2() override;
	u32 GetBlockCount() const override;

	/// False when PCSX2_RUST_GZ=0 asks for the C++ reader.
	static bool IsEnabled();

private:
	PCSX2RsGz* m_gz = nullptr;
	u64 m_size = 0;
	u32 m_span = 0;
};
