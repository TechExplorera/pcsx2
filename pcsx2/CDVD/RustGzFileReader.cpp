// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

#include "CDVD/RustGzFileReader.h"

#include "common/Assertions.h"
#include "common/Console.h"
#include "common/Error.h"

#include <algorithm>
#include <cstdlib>
#include <cstring>

#ifdef PCSX2_RUST_DISC

#include "CDVD/GzippedFileReader.h"
#include "pcsx2_rs.h"

RustGzFileReader::RustGzFileReader() = default;

RustGzFileReader::~RustGzFileReader()
{
	pxAssert(!m_gz);
}

bool RustGzFileReader::IsEnabled()
{
	const char* env = std::getenv("PCSX2_RUST_GZ");
	return !env || std::strcmp(env, "0") != 0;
}

bool RustGzFileReader::Open2(std::string filename, Error* error)
{
	Close2();

	if (pcsx2rs_abi_version() != PCSX2RS_ABI_VERSION)
	{
		Error::SetStringFmt(error, "pcsx2-rs ABI mismatch (library {}, header {}).", pcsx2rs_abi_version(),
			PCSX2RS_ABI_VERSION);
		return false;
	}

	const std::string index_file = GzippedFileReader::GetIndexFileName(filename, error);
	if (index_file.empty())
		return false;

	// Building the index inflates the whole image; log progress every 10%.
	struct Progress
	{
		u64 next_percent = 0;
	} progress_state;
	const auto progress = [](void* userdata, u64 done, u64 total) -> bool {
		Progress* const p = static_cast<Progress*>(userdata);
		const u64 percent = total ? (done * 100) / total : 100;
		if (percent >= p->next_percent)
		{
			if (p->next_percent == 0)
				Console.Warning("This may take a while (but only once). Scanning compressed file to generate a quick access index...");
			else
				Console.WriteLn("  %u%%", static_cast<unsigned>(percent));
			p->next_percent = percent - percent % 10 + 10;
		}
		return true;
	};

	char err[256];
	int32_t source = 0;
	m_gz = pcsx2rs_gz_open(filename.c_str(), index_file.c_str(), progress, &progress_state, &source, err, sizeof(err));
	if (!m_gz)
	{
		Error::SetStringFmt(error, "Index could not be generated for file '{}': {}", filename, err);
		return false;
	}

	if (source == PCSX2RS_GZ_INDEX_LOADED)
		Console.WriteLn("Gzip quick access index read from disk: '%s'", index_file.c_str());
	else if (source == PCSX2RS_GZ_INDEX_BUILT)
		Console.WriteLn("Gzip quick access index file saved to disk: '%s'", index_file.c_str());
	else
		Console.Warning("Can't write gzip index file to disk: '%s'", index_file.c_str());

	m_filename = std::move(filename);
	m_size = pcsx2rs_gz_size(m_gz);
	m_span = pcsx2rs_gz_span(m_gz);
	return true;
}

ThreadedFileReader::Chunk RustGzFileReader::ChunkForOffset(u64 offset)
{
	Chunk chunk = {};
	if (offset >= m_size)
	{
		chunk.chunkID = -1;
	}
	else
	{
		chunk.chunkID = static_cast<s64>(offset / m_span);
		chunk.length = m_span;
		chunk.offset = static_cast<u64>(chunk.chunkID) * m_span;
	}
	return chunk;
}

int RustGzFileReader::ReadChunk(void* dst, s64 chunkID)
{
	if (!m_gz || chunkID < 0)
		return -1;

	const u64 offset = static_cast<u64>(chunkID) * m_span;
	if (offset >= m_size)
		return -1;

	// dst holds chunk.length (= span) bytes, see ThreadedFileReader::GetBlockPtr().
	const size_t len = static_cast<size_t>(std::min<u64>(m_size - offset, m_span));
	char err[256];
	const int read = pcsx2rs_gz_read(m_gz, offset, dst, len, err, sizeof(err));
	if (read < 0)
		Console.Error("(RustGzFileReader) %s", err);
	return read;
}

void RustGzFileReader::Close2()
{
	m_filename.clear();
	pcsx2rs_gz_close(m_gz);
	m_gz = nullptr;
	m_size = 0;
	m_span = 0;
}

u32 RustGzFileReader::GetBlockCount() const
{
	// Rounded up, like GzippedFileReader.
	return static_cast<u32>((m_size + (m_blocksize - 1)) / m_blocksize);
}

#else

RustGzFileReader::RustGzFileReader() = default;
RustGzFileReader::~RustGzFileReader() = default;

bool RustGzFileReader::IsEnabled()
{
	return false;
}

bool RustGzFileReader::Open2(std::string filename, Error* error)
{
	Error::SetString(error, "PCSX2 was built without the Rust disc readers.");
	return false;
}

ThreadedFileReader::Chunk RustGzFileReader::ChunkForOffset(u64 offset)
{
	return {-1, 0, 0};
}

int RustGzFileReader::ReadChunk(void* dst, s64 chunkID)
{
	return -1;
}

void RustGzFileReader::Close2()
{
}

u32 RustGzFileReader::GetBlockCount() const
{
	return 0;
}

#endif
