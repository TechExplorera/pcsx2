// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

#include "CDVD/RustChdFileReader.h"

#include "common/Assertions.h"
#include "common/Console.h"
#include "common/Error.h"
#include "common/ProgressCallback.h"

#include <cstdlib>
#include <cstring>

#ifdef PCSX2_RUST_DISC

#include "pcsx2_rs.h"

RustChdFileReader::RustChdFileReader() = default;

RustChdFileReader::~RustChdFileReader()
{
	pxAssert(!m_chd);
}

bool RustChdFileReader::IsEnabled()
{
	const char* env = std::getenv("PCSX2_RUST_CHD");
	return !env || std::strcmp(env, "0") != 0;
}

bool RustChdFileReader::Open2(std::string filename, Error* error)
{
	Close2();

	if (pcsx2rs_abi_version() != PCSX2RS_ABI_VERSION)
	{
		Error::SetStringFmt(error, "pcsx2-rs ABI mismatch (library {}, header {}).", pcsx2rs_abi_version(),
			PCSX2RS_ABI_VERSION);
		return false;
	}

	char err[256];
	m_chd = pcsx2rs_chd_open(filename.c_str(), err, sizeof(err));
	if (!m_chd)
	{
		Console.Error("Failed to open CHD '%s': %s", filename.c_str(), err);
		Error::SetString(error, err);
		return false;
	}

	m_filename = std::move(filename);
	m_hunkSize = pcsx2rs_chd_hunk_bytes(m_chd);
	// CHD keeps whole 2448-byte CD frames (with the +24 offset of the source image);
	// the rest of PCSX2 trims blocks instead, same as ChdFileReader.
	m_internalBlockSize = pcsx2rs_chd_unit_bytes(m_chd);
	m_totalSize = pcsx2rs_chd_total_bytes(m_chd);

	if (const u32 parents = pcsx2rs_chd_parent_count(m_chd))
		Console.WriteLn("(RustChdFileReader) Opened with %u parent CHD(s).", parents);
	return true;
}

bool RustChdFileReader::Precache2(ProgressCallback* progress, Error* error)
{
	if (!m_chd || !CheckAvailableMemoryForPrecaching(pcsx2rs_chd_file_size(m_chd), error))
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
	if (!pcsx2rs_chd_precache(m_chd, cb, progress, err, sizeof(err)))
	{
		Error::SetString(error, err);
		return false;
	}
	return true;
}

ThreadedFileReader::Chunk RustChdFileReader::ChunkForOffset(u64 offset)
{
	Chunk chunk = {};
	if (offset >= m_totalSize)
	{
		chunk.chunkID = -1;
	}
	else
	{
		chunk.chunkID = static_cast<s64>(offset / m_hunkSize);
		chunk.length = m_hunkSize;
		chunk.offset = static_cast<u64>(chunk.chunkID) * m_hunkSize;
	}
	return chunk;
}

int RustChdFileReader::ReadChunk(void* dst, s64 chunkID)
{
	if (!m_chd || chunkID < 0 || chunkID > UINT32_MAX)
		return -1;

	// dst holds chunk.length (= hunk size) bytes, see ThreadedFileReader::GetBlockPtr().
	char err[256];
	const int read = pcsx2rs_chd_read_hunk(m_chd, static_cast<u32>(chunkID), dst, m_hunkSize, err, sizeof(err));
	if (read < 0)
	{
		Console.Error("(RustChdFileReader) %s", err);
		return 0;
	}
	return read;
}

void RustChdFileReader::Close2()
{
	m_filename.clear();
	pcsx2rs_chd_close(m_chd);
	m_chd = nullptr;
	m_hunkSize = 0;
	m_totalSize = 0;
}

u32 RustChdFileReader::GetBlockCount() const
{
	return static_cast<u32>((m_totalSize - m_dataoffset) / m_internalBlockSize);
}

#else

RustChdFileReader::RustChdFileReader() = default;
RustChdFileReader::~RustChdFileReader() = default;

bool RustChdFileReader::IsEnabled()
{
	return false;
}

bool RustChdFileReader::Open2(std::string filename, Error* error)
{
	Error::SetString(error, "PCSX2 was built without the Rust disc readers.");
	return false;
}

bool RustChdFileReader::Precache2(ProgressCallback* progress, Error* error)
{
	return false;
}

ThreadedFileReader::Chunk RustChdFileReader::ChunkForOffset(u64 offset)
{
	return {-1, 0, 0};
}

int RustChdFileReader::ReadChunk(void* dst, s64 chunkID)
{
	return -1;
}

void RustChdFileReader::Close2()
{
}

u32 RustChdFileReader::GetBlockCount() const
{
	return 0;
}

#endif
