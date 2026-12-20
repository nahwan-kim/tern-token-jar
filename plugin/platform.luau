--!strict
-- Git installs carry all six targets. Archives keep the collector at the root.
local targets: { [string]: { [string]: string } } = {
    macos = { aarch64 = "Darwin-arm64", x86_64 = "Darwin-x86_64" },
    linux = { aarch64 = "Linux-aarch64", x86_64 = "Linux-x86_64" },
    windows = { aarch64 = "Windows-ARM64", x86_64 = "Windows-AMD64" },
}

local function little(bytes: string, offset: number, count: number): number
    local value = 0
    for i = offset + count, offset + 1, -1 do
        value = value * 256 + string.byte(bytes, i)
    end
    return value
end

local function matches(bytes: string, osName: string, arch: string): boolean
    if #bytes < 64 then return false end
    local arm = arch == "aarch64"
    if osName == "macos" then
        return little(bytes, 0, 4) == 0xfeedfacf and little(bytes, 12, 4) == 2
            and little(bytes, 4, 4) == (if arm then 0x100000c else 0x1000007)
    elseif osName == "linux" then
        return bytes:sub(1, 6) == "\127ELF\2\1"
            and little(bytes, 18, 2) == (if arm then 183 else 62)
    elseif osName == "windows" then
        local pe = little(bytes, 60, 4)
        return bytes:sub(1, 2) == "MZ" and pe >= 64 and pe + 26 <= #bytes
            and little(bytes, pe, 4) == 0x4550 and little(bytes, pe + 24, 2) == 0x20b
            and little(bytes, pe + 4, 2) == (if arm then 0xaa64 else 0x8664)
    end
    return false
end

local function verify(done: (string?) -> (), env: { [string]: string }?)
    local host = tern.runtime.os
    local function check(cpu: string): string?
        local arch = if cpu == "arm64" then "aarch64" elseif cpu == "amd64" then "x86_64" else cpu
        local target = targets[host] and targets[host][arch]
        if not target then return nil end
        local dir = tern.plugin.dir
        if tern.fs.exists(dir .. "/bin") then dir ..= "/bin/" .. target end
        local binary = dir .. (if host == "windows" then "/collector.exe" else "/collector")
        local expected = tern.fs.read(dir .. "/collector.sha256", 128):match("^(%x+)%s*$")
        local bytes = tern.fs.read(binary, 32 * 1024 * 1024)
        if matches(bytes, host, arch) and tern.sha256(bytes) == expected then return binary end
        return nil
    end
    local function resolve(cpu: string)
        local ok, path = pcall(check, cpu)
        done(if ok then path else nil)
    end
    if host == "windows" then
        local machine = tern.getenv("PROCESSOR_ARCHITEW6432") or tern.getenv("PROCESSOR_ARCHITECTURE")
        resolve(string.lower(machine or ""))
    elseif host == "macos" or host == "linux" then
        local uname = if host == "macos" then "/usr/bin/uname" else "/bin/uname"
        tern.process.run({ uname, "-m" }, { timeout_ms = 3000, env = env }, function(result)
            if result.status ~= 0 or result.timed_out then return done(nil) end
            resolve(result.stdout:match("^([%w_]+)%s*$") or "")
        end)
    else
        done(nil)
    end
end

return verify
