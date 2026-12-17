-- The script wraps platform.luau as module(tern). Nothing here spawns a collector.
local function zeros(n) return string.rep("\0", n) end
local function images(arm)
    return {
        macos = "\xcf\xfa\xed\xfe" .. (if arm then "\12" else "\7") .. "\0\0\1" .. zeros(4) .. "\2" .. zeros(51),
        linux = "\127ELF\2\1" .. zeros(12) .. (if arm then "\183" else "\62") .. zeros(45),
        windows = "MZ" .. zeros(58) .. "\64\0\0\0PE\0\0" .. (if arm then "\x64\xaa" else "\x64\x86")
            .. zeros(18) .. "\x0b\2",
    }
end

local function probe(root, dir, host, cpu, bytes, expected)
    local binary = dir .. (if host == "windows" then "/collector.exe" else "/collector")
    local verify = module({
        runtime = { os = host }, plugin = { dir = root }, sha256 = tern.sha256,
        getenv = function(key) return if key == "PROCESSOR_ARCHITECTURE" then cpu else nil end,
        process = { run = function(argv, _, cb)
            local uname = if host == "linux" then "/bin/uname" else "/usr/bin/uname"
            if argv[1] ~= uname or argv[2] ~= "-m" then return cb({status = 127}) end
            cb({status = 0, stdout = cpu .. "\n"})
        end },
        fs = { exists = tern.fs.exists, read = function(path)
            if path == binary then return bytes end
            if path == dir .. "/collector.sha256" then return expected end
            error("missing file")
        end },
    })
    local called, result = false, nil
    verify(function(path) assert(not called); called, result = true, path end)
    assert(called)
    return result
end

local platforms = {
    { "macos", "arm64", "Darwin-arm64", true },
    { "macos", "x86_64", "Darwin-x86_64", false },
    { "linux", "aarch64", "Linux-aarch64", true },
    { "linux", "x86_64", "Linux-x86_64", false },
    { "windows", "ARM64", "Windows-ARM64", true },
    { "windows", "AMD64", "Windows-AMD64", false },
}
for _, case in platforms do
    local host, cpu, target, arm = table.unpack(case)
    local bytes = images(arm)[host]
    for _, root in { tern.plugin.dir, tern.plugin.dir .. "/archive" } do
        local dir = if root == tern.plugin.dir then root .. "/bin/" .. target else root
        local function resolve(osName, machine, image, digest)
            return probe(root, dir, osName, machine, image, digest)
        end
        local sum = tern.sha256(bytes)
        local path = dir .. (if host == "windows" then "/collector.exe" else "/collector")
        assert(resolve(host, cpu, bytes, sum) == path, path)
        assert(not resolve(host, cpu, bytes .. "!", sum))
        assert(not resolve(host, cpu, bytes, nil))
        assert(not resolve(host, cpu, nil, sum))
        assert(not resolve(host, if arm then "x86_64" else "arm64", bytes, sum))
        assert(not resolve(host, "unknown", bytes, sum))
        assert(not resolve("unknown", cpu, bytes, sum))
        local otherHost = if host == "macos" then "linux" else "macos"
        local otherCpu = if not arm then "x86_64" elseif otherHost == "macos" then "arm64" else "aarch64"
        assert(not resolve(otherHost, otherCpu, bytes, sum))
    end
end
tern.fs.write(tern.plugin.dir .. "/result", "passed")
