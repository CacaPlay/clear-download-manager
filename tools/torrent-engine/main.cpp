#include <boost/json.hpp>
#include <libtorrent/alert_types.hpp>
#include <libtorrent/hasher.hpp>
#include <libtorrent/magnet_uri.hpp>
#include <libtorrent/read_resume_data.hpp>
#include <libtorrent/session.hpp>
#include <libtorrent/settings_pack.hpp>
#include <libtorrent/torrent_info.hpp>
#include <libtorrent/torrent_status.hpp>
#include <libtorrent/version.hpp>
#include <libtorrent/write_resume_data.hpp>

#include <algorithm>
#include <array>
#include <optional>
#include <atomic>
#include <chrono>
#include <cstdlib>
#include <cstdint>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <map>
#include <memory>
#include <mutex>
#include <set>
#include <stdexcept>
#include <string>
#include <thread>

#ifdef _WIN32
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#else
#include <fcntl.h>
#include <sys/file.h>
#include <unistd.h>
#endif

namespace {
namespace lt = libtorrent;
namespace j = boost::json;
namespace fs = std::filesystem;
using namespace std::chrono_literals;
using clock_type = std::chrono::steady_clock;
constexpr std::size_t max_line = 256 * 1024;
constexpr std::size_t max_manifest = 32 * 1024 * 1024;
constexpr std::size_t max_files = 20'000;

std::string line() {
    std::string result;
    for (;;) {
        const auto c = std::cin.get();
        if (c == EOF) break;
        if (c == '\n') return result;
        if (c == 0 || result.size() >= max_line) break;
        result.push_back(static_cast<char>(c));
    }
    throw std::runtime_error("invalid_protocol_line");
}
void send(const j::object& o) {
    std::cout << j::serialize(o) << '\n' << std::flush;
}
std::string str(const j::object& o, const char* name) {
    const auto& s = o.at(name).as_string();
    if (s.empty() || s.find('\0') != j::string::npos) throw std::runtime_error("invalid_request");
    return std::string(s.data(), s.size());
}
int cap(const j::object& o, const char* name) {
    const auto p = o.if_contains(name);
    if (!p || p->is_null()) return 0;
    const auto n = j::value_to<std::int64_t>(*p);
    if (n < 0 || n > 2'147'483'647) throw std::runtime_error("invalid_transfer_limit");
    return static_cast<int>(n);
}
std::string bytes(const fs::path& p) {
    if (!fs::is_regular_file(fs::symlink_status(p))) throw std::runtime_error("invalid_file");
    const auto size = fs::file_size(p);
    if (size == 0 || size > max_manifest) throw std::runtime_error("invalid_file_size");
    std::ifstream in(p, std::ios::binary);
    std::string data(static_cast<std::size_t>(size), '\0');
    if (!in.read(data.data(), static_cast<std::streamsize>(data.size()))) throw std::runtime_error("invalid_file");
    return data;
}
fs::path utf8_path(const std::string& s) {
    std::u8string text(s.begin(),s.end());
    return fs::path(text);
}
fs::path absolute(const std::string& p) {
    auto file = utf8_path(p);
    if (!file.is_absolute()) throw std::runtime_error("invalid_path");
    return file.lexically_normal();
}
auto load_file(const fs::path& p) {
    const auto data = bytes(p);
    return std::make_shared<lt::torrent_info>(
        lt::span<const char>{data.data(), static_cast<std::ptrdiff_t>(data.size())}, lt::from_span);
}
bool safe_attribute(const fs::path& p) {
#ifdef _WIN32
    const DWORD attrs = GetFileAttributesW(p.c_str());
    if (attrs != INVALID_FILE_ATTRIBUTES && (attrs & FILE_ATTRIBUTE_REPARSE_POINT)) return false;
#endif
    std::error_code ec;
    const auto status = fs::symlink_status(p, ec);
    return (!ec || ec == std::errc::no_such_file_or_directory) && !fs::is_symlink(status);
}

// A former CDM process can still be checkpointing after its pipe closes.
// Exclusively hold the job lock; the OS releases it even after a forced exit.
class JobLock {
#ifdef _WIN32
    HANDLE handle = INVALID_HANDLE_VALUE;
#else
    int handle = -1;
#endif
public:
    explicit JobLock(const fs::path& p) {
        if (!safe_attribute(p)) throw std::runtime_error("unsafe_storage_path");
#ifdef _WIN32
        handle = CreateFileW(p.c_str(),GENERIC_WRITE,0,nullptr,OPEN_ALWAYS,FILE_FLAG_OPEN_REPARSE_POINT,nullptr);
        if (handle == INVALID_HANDLE_VALUE) throw std::runtime_error("torrent_job_already_active");
        BY_HANDLE_FILE_INFORMATION info{};
        if (!GetFileInformationByHandle(handle,&info) || (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT)) {
            CloseHandle(handle);
            throw std::runtime_error("unsafe_storage_path");
        }
#else
        handle = open(p.c_str(),O_CREAT|O_WRONLY|O_NOFOLLOW|O_CLOEXEC,0600);
        if (handle < 0 || flock(handle,LOCK_EX|LOCK_NB) != 0) {
            if (handle >= 0) close(handle);
            throw std::runtime_error("torrent_job_already_active");
        }
#endif
    }
    JobLock(const JobLock&) = delete;
    JobLock& operator=(const JobLock&) = delete;
    ~JobLock() {
#ifdef _WIN32
        CloseHandle(handle);
#else
        close(handle);
#endif
    }
};

bool safe_piece_name(const fs::path& item) {
    const auto u = item.u8string();
    if (u.empty() || u.size() > 255 || u.back() == u8'.' || u.back() == u8' ') return false;
    std::string stem;
    bool extension = false;
    for (const auto c : u) {
        if (c < 0x20 || c == 0x7f || std::u8string_view(u8"<>:\"|?*\\/").find(c) != std::u8string_view::npos)
            return false;
        if (c == u8'.') extension = true;
        if (!extension)
            stem.push_back(static_cast<char>((c >= u8'a' && c <= u8'z') ? c - (u8'a' - u8'A') : c));
    }
    while (!stem.empty() && stem.back() == ' ') stem.pop_back();
    if (stem == "CON" || stem == "NUL" || stem == "PRN" || stem == "AUX" || stem == "CONIN$" || stem == "CONOUT$")
        return false;
    if (stem.starts_with("COM") || stem.starts_with("LPT")) {
        const auto tail = stem.substr(3);
        if ((tail.size() == 1 && tail.front() >= '1' && tail.front() <= '9')
            || tail == "\xC2\xB9" || tail == "\xC2\xB2" || tail == "\xC2\xB3") return false;
    }
    return true;
}

j::array inspect(const lt::torrent_info& t, const fs::path& dest) {
    j::array result;
    const auto& store = t.layout();
    if (static_cast<std::size_t>(store.num_files()) > max_files) throw std::runtime_error("too_many_files");
    for (const auto i : store.file_range()) {
        if (store.pad_file_at(i)) continue;
        if (store.file_flags(i) & lt::file_storage::flag_symlink)
            throw std::runtime_error("unsafe_payload_path");
        auto encoded = store.file_path(i);
        auto rel = utf8_path(encoded);
        if (rel.empty() || rel.has_root_path()) throw std::runtime_error("unsafe_payload_path");
        auto file = dest;
        for (const auto& item : rel) {
            if (!safe_piece_name(item)) throw std::runtime_error("unsafe_payload_path");
            if (!dest.empty()) {
                file /= item;
                if (!safe_attribute(file)) throw std::runtime_error("unsafe_payload_path");
            }
        }
        const auto normalized = rel.generic_u8string();
        result.emplace_back(j::object{{"index",static_cast<int>(i)},
            {"path",std::string(normalized.begin(),normalized.end())},{"bytes",store.file_size(i)}});
    }
    return result;
}

// Offline and read-only. BEP 52 leaves hash each actual 16 KiB block;
// an incomplete tree is padded with all-zero leaf hashes, not zero-filled blocks.
bool verify_v2(const lt::torrent_info& ti, const fs::path& dir) {
    if (!ti.info_hashes().has_v2() || !fs::is_directory(dir) || !safe_attribute(dir))
        throw std::runtime_error("torrent_verification_unavailable");
    static_cast<void>(inspect(ti,dir));
    const auto& files = ti.layout();
    for (const auto i : files.file_range()) {
        if (files.pad_file_at(i)) continue;
        const auto p = dir / utf8_path(files.file_path(i));
        const auto size = files.file_size(i);
        std::error_code error;
        if (!fs::is_regular_file(fs::symlink_status(p,error)) || error
            || fs::file_size(p,error) != static_cast<std::uint64_t>(size) || error) return false;
        if (size == 0) continue;
        std::ifstream input(p,std::ios::binary);
        if (!input) return false;
        std::array<char,16384> block{};
        std::array<std::optional<lt::sha256_hash>,64> rows{};
        auto leaf = [&](lt::sha256_hash hash) {
            for (auto& row : rows) {
                if (!row) { row = hash; return; }
                lt::hasher256 pair(row->data(),32);
                pair.update({hash.data(),32});
                hash = pair.final();
                row.reset();
            }
            throw std::runtime_error("torrent_verification_unavailable");
        };
        std::uint64_t count = 0;
        for (auto remaining = size; remaining > 0;) {
            const auto n = std::min<std::int64_t>(remaining,static_cast<std::int64_t>(block.size()));
            if (!input.read(block.data(),static_cast<std::streamsize>(n))) return false;
            leaf(lt::hasher256(block.data(),static_cast<int>(n)).final());
            remaining -= n;
            ++count;
        }
        std::uint64_t padded = 1;
        while (padded < count) padded *= 2;
        for (; count < padded; ++count) leaf(lt::sha256_hash{});
        auto root = std::find_if(rows.cbegin(),rows.cend(),[](const auto& v){ return v.has_value(); });
        if (root == rows.cend() || root->value() != files.root(i) || input.peek() != EOF) return false;
    }
    return true;
}

bool identities_match(const lt::info_hash_t& required, const lt::info_hash_t& actual) {
    return (required.has_v1() || required.has_v2())
        && (!required.has_v1() || (actual.has_v1() && required.v1 == actual.v1))
        && (!required.has_v2() || (actual.has_v2() && required.v2 == actual.v2));
}

bool persist(lt::session& session, const lt::torrent_handle& h, const fs::path& path) {
    h.save_resume_data(lt::torrent_handle::flush_disk_cache | lt::torrent_handle::save_info_dict);
    const auto end = clock_type::now() + 5s;
    while (clock_type::now() < end) {
        session.wait_for_alert(100ms);
        std::vector<lt::alert*> events;
        session.pop_alerts(&events);
        for (const auto* ev : events) {
            if (const auto* pulse = lt::alert_cast<lt::save_resume_data_alert>(ev)) {
                auto data = lt::write_resume_data_buf(pulse->params);
                auto tmp = path; tmp += ".tmp";
                if (!safe_attribute(tmp) || !safe_attribute(path) || data.size() > max_manifest) return false;
                std::ofstream out(tmp, std::ios::binary | std::ios::trunc);
                out.write(data.data(), static_cast<std::streamsize>(data.size()));
                out.close();
                if (!out) return false;
#ifdef _WIN32
                return MoveFileExW(tmp.c_str(), path.c_str(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) != 0;
#else
                std::error_code ec;
                fs::rename(tmp, path, ec);
                return !ec;
#endif
            }
            if (lt::alert_cast<lt::save_resume_data_failed_alert>(ev)) return false;
        }
    }
    return false;
}

using FilePriorities = std::map<int, lt::download_priority_t>;

FilePriorities priorities(const j::value& map) {
    FilePriorities result;
    if (!map.is_object() || map.as_object().size() > max_files)
        throw std::runtime_error("invalid_file_priorities");
    for (const auto& entry : map.as_object()) {
        const std::string key(entry.key());
        if (key.empty() || key.size() > 5
            || !std::all_of(key.begin(),key.end(),[](char c){ return c >= '0' && c <= '9'; }))
            throw std::runtime_error("invalid_file_priorities");
        const auto index = std::stoi(key);
        const auto priority = j::value_to<int>(entry.value());
        if (static_cast<std::size_t>(index) >= max_files || (priority != 1 && priority != 7)
            || !result.emplace(index, lt::download_priority_t{static_cast<std::uint8_t>(priority)}).second)
            throw std::runtime_error("invalid_file_priorities");
    }
    return result;
}

struct PriorityUpdate {
    std::uint64_t revision;
    FilePriorities desired;
};
struct Commands {
    std::atomic_bool stop{false};
    std::mutex mutex;
    std::optional<PriorityUpdate> pending;
};

void run(const j::object& start) {
    const auto kind = str(start,"source_kind");
    const auto src = str(start,"source");
    auto dest = absolute(str(start,"destination"));
    auto resume_path = absolute(str(start,"resume_path"));
    if (!fs::is_directory(dest) || !safe_attribute(dest)
        || !fs::is_directory(resume_path.parent_path()) || !safe_attribute(resume_path.parent_path())
        || !safe_attribute(resume_path)) throw std::runtime_error("unsafe_storage_path");
    auto lock_path = resume_path; lock_path += ".lock";
    JobLock lock(lock_path);
    std::set<int> selected;
    if (const auto indices = start.if_contains("file_indices"); indices && !indices->is_null()) {
        if (indices->as_array().empty() || indices->as_array().size() > max_files)
            throw std::runtime_error("invalid_selection");
        for (const auto& i : indices->as_array()) {
            const auto idx = j::value_to<int>(i);
            if (idx < 0 || static_cast<std::size_t>(idx) >= max_files || !selected.insert(idx).second)
                throw std::runtime_error("invalid_selection");
        }
    }
    const auto initial = start.if_contains("file_priorities");
    if (initial && (kind != "file" || selected.empty()))
        throw std::runtime_error("invalid_file_priorities");
    const auto initial_priorities = initial ? priorities(*initial) : FilePriorities{};
    lt::add_torrent_params plan;
    if (kind == "file") {
        plan.ti = load_file(absolute(src));
        plan.info_hashes = plan.ti->info_hashes();
    } else if (kind == "magnet") {
        plan = lt::parse_magnet_uri(src);
    } else throw std::runtime_error("invalid_source_kind");
    const auto expected = plan.info_hashes;
    const int seed_seconds = cap(start,"seed_seconds");
    const int peers = cap(start,"max_peers");
    const int down = cap(start,"download_limit");
    const int up = cap(start,"upload_limit");
    // Restore only validated progress fields. Host inputs control paths, trackers and limits.
    if (fs::is_regular_file(resume_path)) {
        try {
            const auto state = bytes(resume_path);
            auto saved = lt::read_resume_data({state.data(),static_cast<std::ptrdiff_t>(state.size())});
            if (identities_match(expected,saved.info_hashes)) {
                if (!plan.ti && saved.ti && identities_match(expected,saved.ti->info_hashes())) plan.ti = saved.ti;
                // Recheck on next run instead of trusting unchecked piece/rename state.
            }
        } catch (const std::exception&) { /* A stale checkpoint does not replace the requested source. */ }
    }
    const auto utf8_dest = dest.u8string();
    plan.save_path.assign(utf8_dest.begin(),utf8_dest.end());
    plan.storage_mode = lt::storage_mode_sparse;
    plan.flags &= ~(lt::torrent_flags::auto_managed|lt::torrent_flags::paused);
    if (!plan.ti) plan.flags |= lt::torrent_flags::upload_mode | lt::torrent_flags::default_dont_download;
    auto apply_selection = [&](const lt::torrent_info& ti, const FilePriorities& desired) {
        static_cast<void>(inspect(ti,dest));
        const auto& store = ti.layout();
        auto prio = std::vector<lt::download_priority_t>(static_cast<std::size_t>(store.num_files()),lt::dont_download);
        for (auto i : store.file_range())
            if (!store.pad_file_at(i) && (selected.empty() || selected.contains(static_cast<int>(i))))
                prio[static_cast<std::size_t>(static_cast<int>(i))] = lt::default_priority;
        for (auto i : selected) {
            if (static_cast<std::size_t>(i) >= prio.size() || prio[static_cast<std::size_t>(i)] == lt::dont_download)
                throw std::runtime_error("invalid_selection");
        }
        for (const auto& entry : desired) {
            const auto i = static_cast<std::size_t>(entry.first);
            if (i >= prio.size() || prio[i] == lt::dont_download)
                throw std::runtime_error("invalid_file_priorities");
            prio[i] = entry.second;
        }
        return prio;
    };
    if (plan.ti) plan.file_priorities = apply_selection(*plan.ti,initial_priorities);
    lt::settings_pack options;
    options.set_str(lt::settings_pack::listen_interfaces,"0.0.0.0:0,[::]:0");
    options.set_bool(lt::settings_pack::enable_lsd,false);
    options.set_bool(lt::settings_pack::enable_upnp,false);
    options.set_bool(lt::settings_pack::enable_natpmp,false);
    options.set_int(lt::settings_pack::alert_mask, static_cast<int>(static_cast<unsigned>(lt::alert_category::error)));
    lt::session session(std::move(options));
    auto h = session.add_torrent(plan);
    if (plan.ti) {
        const auto& paths = plan.ti->layout();
        for (const auto i : paths.file_range()) {
            if (!paths.pad_file_at(i) && fs::is_regular_file(dest / utf8_path(paths.file_path(i)))) {
                h.force_recheck();
                break;
            }
        }
    }
    if (down) h.set_download_limit(down);
    if (up) h.set_upload_limit(up);
    if (peers) h.set_max_connections(peers);
    bool metadata_ok = static_cast<bool>(plan.ti);
    auto incoming = std::make_shared<Commands>();
    std::thread([incoming, allow_priorities=initial != nullptr] {
        try {
            for (;;) {
                const auto command = j::parse(line()).as_object();
                const auto verb = str(command,"command");
                if (verb == "stop") break;
                if (verb != "set_priorities" || !allow_priorities)
                    throw std::runtime_error("invalid_command");
                auto desired = priorities(command.at("file_priorities"));
                const auto revision = j::value_to<std::uint64_t>(command.at("revision"));
                if (revision == 0) throw std::runtime_error("invalid_priority_revision");
                std::lock_guard guard(incoming->mutex);
                if (incoming->pending) throw std::runtime_error("priority_update_in_flight");
                incoming->pending = PriorityUpdate{revision,std::move(desired)};
            }
        } catch (const std::exception&) {}
        incoming->stop = true;
    }).detach();
    if (initial) send({{"event","priority_applied"},{"revision",0}});
    std::optional<std::pair<std::uint64_t,std::vector<lt::download_priority_t>>> applying;
    std::uint64_t last_priority_revision = 0;
    auto seed_end = clock_type::time_point::max();
    auto report_at = clock_type::time_point::min();
    const auto progress = [&] {
        // One cell per piece on small torrents, contiguous groups on larger ones.
        const auto s = h.status(lt::torrent_handle::query_pieces
                              | lt::torrent_handle::query_accurate_download_counters);
        const auto& pieces = s.pieces;
        const int count = pieces.size();
        const int cells = std::min(count, 96);
        std::string map;
        map.reserve(cells);
        for (int cell = 0; cell < cells; ++cell) {
            const auto start = static_cast<int>(static_cast<std::int64_t>(cell) * count / cells);
            const auto end = static_cast<int>(static_cast<std::int64_t>(cell + 1) * count / cells);
            int present = 0;
            for (int i = start; i < end; ++i)
                if (pieces[lt::piece_index_t{i}]) ++present;
            map.push_back(present == 0 ? '0' : present == end - start ? '2' : '1');
        }
        const char* phase = !s.has_metadata ? "metadata"
            : (s.state == lt::torrent_status::checking_files || s.state == lt::torrent_status::checking_resume_data) ? "checking"
            : s.is_finished ? "finished"
            : s.download_payload_rate > 0 ? "receiving"
            : s.num_peers == 0 ? "no_peers" : "waiting";
        send({{"event","progress"},{"piece_map",map},{"phase",phase},{"downloaded_bytes",s.total_wanted_done},{"total_bytes",s.has_metadata?j::value(s.total_wanted):j::value(nullptr)},
              {"download_bps",s.download_payload_rate},{"upload_bps",s.upload_payload_rate},
              {"uploaded_bytes",s.total_payload_upload},{"peers",s.num_peers},
              {"seeders",std::max(0,s.num_seeds)},{"seeding",seed_seconds > 0 && seed_end != clock_type::time_point::max()}});
    };
    for (;;) {
        const auto s = h.status(lt::status_flags_t{});
        if (s.errc) throw std::runtime_error("torrent_transfer_failed");
        if (incoming->stop) {
            h.pause();
            // Downloaded data remains. Resume always rechecks before trusting bytes.
            static_cast<void>(persist(session,h,resume_path));
            send({{"event","stopped"}});
            return;
        }
        if (!metadata_ok && s.has_metadata) {
            auto ti = h.torrent_file();
            if (!ti || !identities_match(expected,ti->info_hashes())) throw std::runtime_error("metadata_identity_mismatch");
            h.prioritize_files(apply_selection(*ti,{}));
            h.unset_flags(lt::torrent_flags::upload_mode | lt::torrent_flags::default_dont_download);
            metadata_ok = true;
        }
        if (initial && !s.is_finished) {
            std::optional<PriorityUpdate> update;
            {
                std::lock_guard guard(incoming->mutex);
                update = std::move(incoming->pending);
                incoming->pending.reset();
            }
            if (update) {
                if (applying || update->revision <= last_priority_revision)
                    throw std::runtime_error("invalid_priority_revision");
                auto desired = apply_selection(*plan.ti,update->desired);
                h.prioritize_files(desired);
                applying.emplace(update->revision,std::move(desired));
            }
            if (applying && h.get_file_priorities() == applying->second) {
                last_priority_revision = applying->first;
                applying.reset();
                send({{"event","priority_applied"},{"revision",last_priority_revision}});
            }
        }
        const auto now = clock_type::now();
        if (metadata_ok && s.is_finished && seed_end == clock_type::time_point::max())
            seed_end = now + std::chrono::seconds(seed_seconds);
        if (now >= seed_end) {
            h.pause();
            progress();
            static_cast<void>(persist(session,h,resume_path));
            send({{"event","done"}});
            return;
        }
        if (now >= report_at) {
            progress();
            report_at = now + 1s;
        }
        std::this_thread::sleep_for(150ms);
    }
}
} // namespace

int main(int argc, char** argv) {
    bool pipe_worker = false;
    try {
        if (argc != 2) throw std::runtime_error("invalid_command");
        const auto verb = std::string(argv[1]);
        if (verb == "--version") {
            std::cout << "cdm-torrent-engine protocol=1 libtorrent " << LIBTORRENT_VERSION << '\n';
            return 0;
        }
        if (verb != "inspect" && verb != "verify-v2" && verb != "run") throw std::runtime_error("invalid_command");
        const auto request = j::parse(line()).as_object();
        if (j::value_to<int>(request.at("protocol")) != 1) throw std::runtime_error("invalid_protocol_version");
        if (verb == "inspect") {
            if (str(request,"source_kind") != "file") throw std::runtime_error("invalid_source_kind");
            const auto t = load_file(absolute(str(request,"source")));
            const auto h = t->info_hashes();
            send({{"event","metadata"},{"format",h.has_v2()?(h.has_v1()?"hybrid":"v2"):"v1"},
                  {"files",inspect(*t,{})}});
        } else if (verb == "verify-v2") {
            if (str(request,"source_kind") != "file") throw std::runtime_error("invalid_source_kind");
            const auto t = load_file(absolute(str(request,"source")));
            send({{"event","verified"},{"matches",verify_v2(*t,absolute(str(request,"destination")))}});
        } else {
            pipe_worker = true;
            run(request);
            // A private input reader may still be waiting for the parent's
            // pipe EOF. Local workers and session have shut down at this point;
            // stdout is flushed, and no global iostream teardown may race it.
            std::_Exit(0);
        }
        return 0;
    } catch (const std::exception&) {
        // Stable public error; never echo a path, tracker passkey or signed URL.
        try { send({{"event","error"},{"message","torrent_engine_request_failed"}}); } catch (...) {}
        if (pipe_worker) std::_Exit(1);
        return 1;
    }
}
