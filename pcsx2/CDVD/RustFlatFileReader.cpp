// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

#include "CDVD/RustFlatFileReader.h"

#include "common/Assertions.h"
#include "common/Console.h"
#include "common/Error.h"
#include "common/ProgressCallback.h"

#include <algorithm>
#include <cstdlib>
#include <cstring>

#ifdef PCSX2_RUST_DISC

#include "pcsx2_rs.h"

static constexpr u64 CHUNK_SIZE = PCSX2RS_FLAT_CHUNK_SIZE;

RustFlatFileReader::RustFlatFileReader() = default;

RustFlatFileReader::~RustFlatFileReader()
{
	pxAssert(!m_flat);
}

bool RustFlatFileReader::IsEnabled()
{
	const char* env = std::getenv("PCSX2_RUST_ISO");
	return !env || std::strcmp(env, "0") != 0;
}

bool RustFlatFileReader::Open2(std::string filename, Error* error)
{
	Close2();

	if (pcsx2rs_abi_version() != PCSX2RS_ABI_VERSION)
	{
		Error::SetStringFmt(error, "pcsx2-rs ABI mismatch (library {}, header {}).", pcsx2rs_abi_version(),
			PCSX2RS_ABI_VERSION);
		return false;
	}

	char err[256];
	m_flat = pcsx2rs_flat_open(filename.c_str(), err, sizeof(err));
	if (!m_flat)
	{
		Error::SetString(error, err);
		return false;
	}

	m_filename = std::move(filename);
	m_fileSize = pcsx2rs_flat_size(m_flat);
	return true;
}

bool RustFlatFileReader::Precache2(ProgressCallback* progress, Error* error)
{
	if (!m_flat || !CheckAvailableMemoryForPrecaching(m_fileSize, error))
		return false;

	progress->SetProgressRange(100);
	const auto cb = [](void* userdata, u64 done, u64 total) -> bool {
		ProgressCallback* const pc = static_cast<ProgressCallback*>(userdata);
		if (pc->IsCancelled())
			return false;
		pc->SetProgressValue(total ? static_cast<u32>((done * 100) / total) : 100);
		return true;
	};

	char err[256];
	if (!pcsx2rs_flat_precache(m_flat, cb, progress, err, sizeof(err)))
	{
		Error::SetString(error, err);
		return false;
	}
	return true;
}

ThreadedFileReader::Chunk RustFlatFileReader::ChunkForOffset(u64 offset)
{
	Chunk chunk = {};
	if (offset >= m_fileSize)
	{
		chunk.chunkID = -1;
	}
	else
	{
		chunk.chunkID = static_cast<s64>(offset / CHUNK_SIZE);
		chunk.offset = static_cast<u64>(chunk.chunkID) * CHUNK_SIZE;
		chunk.length = static_cast<u32>(std::min<u64>(m_fileSize - chunk.offset, CHUNK_SIZE));
	}
	return chunk;
}

int RustFlatFileReader::ReadChunk(void* dst, s64 chunkID)
{
	if (!m_flat || chunkID < 0)
		return -1;

	const u64 offset = static_cast<u64>(chunkID) * CHUNK_SIZE;
	if (offset >= m_fileSize)
		return -1;

	// dst holds chunk.length bytes, see ThreadedFileReader::GetBlockPtr().
	const size_t len = static_cast<size_t>(std::min<u64>(m_fileSize - offset, CHUNK_SIZE));
	char err[256];
	const int read = pcsx2rs_flat_read_chunk(m_flat, static_cast<u64>(chunkID), dst, len, err, sizeof(err));
	if (read < 0)
	{
		Console.Error("(RustFlatFileReader) %s", err);
		return 0;
	}
	return read;
}

void RustFlatFileReader::Close2()
{
	m_filename.clear();
	pcsx2rs_flat_close(m_flat);
	m_flat = nullptr;
	m_fileSize = 0;
}

u32 RustFlatFileReader::GetBlockCount() const
{
	return static_cast<u32>(m_fileSize / m_blocksize);
}

#else

RustFlatFileReader::RustFlatFileReader() = default;
RustFlatFileReader::~RustFlatFileReader() = default;

bool RustFlatFileReader::IsEnabled()
{
	return false;
}

bool RustFlatFileReader::Open2(std::string filename, Error* error)
{
	Error::SetString(error, "PCSX2 was built without the Rust disc readers.");
	return false;
}

bool RustFlatFileReader::Precache2(ProgressCallback* progress, Error* error)
{
	return false;
}

ThreadedFileReader::Chunk RustFlatFileReader::ChunkForOffset(u64 offset)
{
	return {-1, 0, 0};
}

int RustFlatFileReader::ReadChunk(void* dst, s64 chunkID)
{
	return -1;
}

void RustFlatFileReader::Close2()
{
}

u32 RustFlatFileReader::GetBlockCount() const
{
	return 0;
}

#endif
