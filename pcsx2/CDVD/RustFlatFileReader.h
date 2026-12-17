// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

#pragma once

#include "ThreadedFileReader.h"

struct PCSX2RsFlat;

/// Uncompressed image (ISO, BIN, IMG, ...) reader backed by rust/pcsx2-rs/src/disc/flat.rs.
/// Linux only; used instead of FlatFileReader when built with PCSX2_RUST_DISC,
/// unless the environment variable PCSX2_RUST_ISO is set to 0.
class RustFlatFileReader final : public ThreadedFileReader
{
	DeclareNoncopyableObject(RustFlatFileReader);

public:
	RustFlatFileReader();
	~RustFlatFileReader() override;

	bool Open2(std::string filename, Error* error) override;
	bool Precache2(ProgressCallback* progress, Error* error) override;
	Chunk ChunkForOffset(u64 offset) override;
	int ReadChunk(void* dst, s64 chunkID) override;
	void Close2() override;
	u32 GetBlockCount() const override;

	/// False when PCSX2_RUST_ISO=0 asks for the C++ reader.
	static bool IsEnabled();

private:
	PCSX2RsFlat* m_flat = nullptr;
	u64 m_fileSize = 0;
};
