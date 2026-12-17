// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

#include "CDVD/RustCsoFileReader.h"

#include "common/Assertions.h"
#include "common/Console.h"
#include "common/Error.h"
#include "common/ProgressCallback.h"

#ifdef PCSX2_RUST_DISC

#include "pcsx2_rs.h"

RustCsoFileReader::RustCsoFileReader() = default;

RustCsoFileReader::~RustCsoFileReader()
{
	pxAssert(!m_cso);
}

bool RustCsoFileReader::Open2(std::string filename, Error* error)
{
	Close2();

	if (pcsx2rs_abi_version() != PCSX2RS_ABI_VERSION)
	{
		Error::SetStringFmt(error, "pcsx2-rs ABI mismatch (library {}, header {}).", pcsx2rs_abi_version(),
			PCSX2RS_ABI_VERSION);
		return false;
	}

	char err[256];
	m_cso = pcsx2rs_cso_open(filename.c_str(), err, sizeof(err));
	if (!m_cso)
	{
		Error::SetString(error, err);
		return false;
	}

	m_filename = std::move(filename);
	m_frameSize = pcsx2rs_cso_frame_size(m_cso);
	m_totalSize = pcsx2rs_cso_total_bytes(m_cso);
	return true;
}

bool RustCsoFileReader::Precache2(ProgressCallback* progress, Error* error)
{
	if (!m_cso || !CheckAvailableMemoryForPrecaching(pcsx2rs_cso_file_size(m_cso), error))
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
	if (!pcsx2rs_cso_precache(m_cso, cb, progress, err, sizeof(err)))
	{
		Error::SetString(error, err);
		return false;
	}
	return true;
}

ThreadedFileReader::Chunk RustCsoFileReader::ChunkForOffset(u64 offset)
{
	Chunk chunk = {};
	if (offset >= m_totalSize)
	{
		chunk.chunkID = -1;
	}
	else
	{
		chunk.chunkID = static_cast<s64>(offset / m_frameSize);
		chunk.length = m_frameSize;
		chunk.offset = static_cast<u64>(chunk.chunkID) * m_frameSize;
	}
	return chunk;
}

int RustCsoFileReader::ReadChunk(void* dst, s64 chunkID)
{
	if (!m_cso || chunkID < 0 || chunkID > UINT32_MAX)
		return -1;

	// dst holds chunk.length (= frame size) bytes, see ThreadedFileReader::GetBlockPtr().
	char err[256];
	const int read = pcsx2rs_cso_read_frame(m_cso, static_cast<u32>(chunkID), dst, m_frameSize, err, sizeof(err));
	if (read < 0)
	{
		Console.Error("(RustCsoFileReader) %s", err);
		return 0;
	}
	return read;
}

void RustCsoFileReader::Close2()
{
	m_filename.clear();
	pcsx2rs_cso_close(m_cso);
	m_cso = nullptr;
	m_frameSize = 0;
	m_totalSize = 0;
}

u32 RustCsoFileReader::GetBlockCount() const
{
	return static_cast<u32>((m_totalSize - m_dataoffset) / m_blocksize);
}

#else

RustCsoFileReader::RustCsoFileReader() = default;
RustCsoFileReader::~RustCsoFileReader() = default;

bool RustCsoFileReader::Open2(std::string filename, Error* error)
{
	Error::SetString(error, "PCSX2 was built without the Rust disc readers.");
	return false;
}

bool RustCsoFileReader::Precache2(ProgressCallback* progress, Error* error)
{
	return false;
}

ThreadedFileReader::Chunk RustCsoFileReader::ChunkForOffset(u64 offset)
{
	return {-1, 0, 0};
}

int RustCsoFileReader::ReadChunk(void* dst, s64 chunkID)
{
	return -1;
}

void RustCsoFileReader::Close2()
{
}

u32 RustCsoFileReader::GetBlockCount() const
{
	return 0;
}

#endif
