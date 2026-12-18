--!strict
type Window = { group: string, slot: string, used_percent: number?, remaining_percent: number?, minutes: number?, resets_at: number? }
type Credit = { left: number, expires_at: number?, fable: boolean }
type Snapshot = { owner: string?, collected_at: number, windows: { Window }, reset_credits: { Credit }?,
    codex_reset: { left: number, expires_at: number? }? }

export type Account = { id: string, label: string, status: string, snapshot: Snapshot?, preferred: string? }
export type State = {
    title: string, provider: string, enabled: boolean,
    accounts: { Account }, host: string, index: number, page: number,
    busy: boolean, refreshAfter: number, issue: string?, statusLine: boolean?, managing: boolean?,
}

local messages: { [string]: string } = {
    hidden = "숨김 · 조회 안 함",
    duplicate = "같은 계정 중복 로그인",
    discovery_failed = "계정 목록 조회 실패",
    checking = "조회 중",
    awaiting_statusline = "Claude Code 상태줄 연결 대기 중",
    stale = "5분 이상 지난 결과",
    ok = "최신 결과",
    unsupported_account = "ChatGPT 계정 필요",
    unavailable = "한도 미제공",
    invalid_response = "응답 형식 오류",
    timed_out = "조회 시간 초과",
    failed = "조회 실패",
    package_error = "수집기 파일·권한 확인",
    profile_permissions = "로그인 폴더·파일 권한 확인",
}

local card = { perPage = 4 }

local function message(state: State, status: string): string
    if state.statusLine then
        if status == "ok" then return "상태줄 수신 완료" end
        if status == "unavailable" then return "상태줄에 유효한 한도 없음" end
        if status == "profile_permissions" then return "저장된 한도 파일 권한 확인" end
    elseif state.provider == "claude" then
        if status == "login_required" then return "Claude 구독 로그인 확인" end
        if status == "failed" or status == "invalid_response" then return "Claude Code 버전·연결 확인" end
    end
    if status == "missing_cli" then
        local cli = if state.provider == "antigravity" then "agy" else state.title
        return cli .. " CLI 없음 · 설치 경로 확인"
    end
    if state.provider == "grok" and status == "failed" then return "Grok 실행 상태·버전 확인" end
    if status == "login_required" then return state.title .. " 로그인 필요" end
    return messages[status]
end

local function remaining(w: Window): number?
    -- Subtract in tenths so 99.9% used leaves 0.1%, not a value just below it.
    return if w.used_percent then (1000 - w.used_percent * 10) / 10 else w.remaining_percent
end

local function percent(n: number?): string
    if not n then return "미제공" end
    if n > 0 and n < 0.1 then return "<0.1%" end
    if n < 100 and n > 99.9 then return ">99.9%" end
    return tostring(math.round(n * 10) / 10) .. "%"
end

function card.key(w: Window): string
    return w.group .. ":" .. w.slot
end

local function period(w: Window): string
    local m = w.minutes
    if not m and w.slot == "plan" then return "요금제" end
    if not m then return if w.slot == "primary" then "기본" elseif w.slot == "secondary" then "추가" else "기타" end
    if m == 10080 then return "주간" end
    if m % 1440 == 0 then return tostring(m / 1440) .. "일" end
    if m % 60 == 0 then return tostring(m / 60) .. "시간" end
    return tostring(m) .. "분"
end

local function stamp(t: number): string
    local ok, text = pcall(function() return os.date("%m/%d %H:%M", t) end)
    return if ok and type(text) == "string" then text else "시각 미제공"
end

local function representative(account: Account): Window?
    local data = account.snapshot
    if not data then return nil end
    for _, w in data.windows do
        if card.key(w) == account.preferred then return w end
    end
    return data.windows[1]
end

local function summary(state: State): WidgetView
    if #state.accounts == 0 then return { text = if state.issue then "—" else "…" } end
    local values: { string } = {}
    local gauge: number? = nil
    for _, account in state.accounts do
        if account.status == "hidden" or account.status == "duplicate" then continue end
        local w = representative(account)
        local n = if w then remaining(w) else nil
        if account.status == "checking" then
            table.insert(values, "…")
        elseif not n then
            table.insert(values, "—")
        elseif account.status ~= "ok" then
            table.insert(values, "이전 " .. percent(n))
        else
            table.insert(values, percent(n))
            gauge = n / 100
        end
    end
    return { text = if #values == 0 then "숨김" else table.concat(values, " · "),
        value = if #values == 1 then gauge else nil }
end

local function limitName(state: State, w: Window): string
    local group = w.group:gsub("^Group (%x%x%x%x%x%x).*$", "그룹 %1")
    return if group == state.title then period(w) else group .. " · " .. period(w)
end

local function gauge(n: number): string
    local segments = 10
    local filled = math.round(n * segments / 100)
    if n > 0 and n < 100 then filled = math.clamp(filled, 1, segments - 1) end
    return string.rep("▰", filled) .. string.rep("▱", segments - filled)
end

local function creditRows(data: Snapshot): { WidgetCardRow }
    local summary = data.codex_reset
    if summary then
        local text = tostring(summary.left) .. "개"
        local expiry = summary.expires_at
        if expiry and expiry > os.time() then
            text ..= (if summary.left > 1 then " · 첫 만료 " else " · 만료 ") .. stamp(expiry)
        elseif expiry then
            text = "갱신 필요"
        end
        return { { label = "리셋권", text = text } }
    end
    local credits = data.reset_credits
    if not credits then return { { label = "리셋권", text = "확인 불가", tone = "muted" } } end
    local rows: { WidgetCardRow } = {}
    local now = os.time()
    for _, fable in { false, true } do
        local count, firstExpiry = 0, nil :: number?
        local differentExpiry = false
        for _, credit in credits do
            local expiry = credit.expires_at
            if credit.left == 0 or credit.fable ~= fable or (expiry and expiry <= now) then continue end
            if count > 0 and expiry ~= firstExpiry then differentExpiry = true end
            count += credit.left
            if expiry and (not firstExpiry or expiry < firstExpiry) then firstExpiry = expiry end
        end
        if count > 0 then
            local text = tostring(count) .. "개"
            if firstExpiry then text ..= " · " .. (if differentExpiry then "첫 만료 " else "만료 ") .. stamp(firstExpiry) end
            table.insert(rows, { label = if fable then "Fable 리셋권" else "주간 리셋권", text = text })
        end
    end
    if #rows == 0 then table.insert(rows, { label = "리셋권", text = "0개", tone = "muted" }) end
    return rows
end

local function overview(state: State, rows: { WidgetCardRow })
    -- Keep each account together unless its own limits exceed a page.
    local page: { WidgetCardRow } = {}
    local pages: { { WidgetCardRow } } = { page }
    local function reserve(size: number)
        if #page + size > 28 then
            page = {}
            table.insert(pages, page)
        end
    end
    for _, item in state.accounts do
        if item.status == "hidden" or item.status == "duplicate" then continue end
        local data = item.snapshot
        local current = item.status == "ok"
        local heading: WidgetCardRow = { label = item.label, text = if current then "────────────────" else message(state, item.status),
            tone = if current or item.status == "checking" then "muted" else "warn" }
        if not data or item.status == "checking" then
            reserve(1)
            table.insert(page, heading)
            continue
        end
        local hasCredits = state.provider == "codex" or (state.provider == "claude" and data.reset_credits ~= nil)
        local credits: { WidgetCardRow } = if hasCredits and current then creditRows(data) else {}
        local step = math.floor((27 - #credits) / 2)
        for first = 1, #data.windows, step do
            local last = math.min(first + step - 1, #data.windows)
            local final = last == #data.windows
            reserve(1 + 2 * (last - first + 1) + (if final then #credits else 0))
            table.insert(page, heading)
            for i = first, last do
                local w = data.windows[i]
                local n = remaining(w)
                local text = if n then gauge(n) .. "  " .. percent(n) .. " 남음" else percent(n)
                table.insert(page, { label = limitName(state, w), text = if current then text else "이전 " .. text,
                    tone = if current then "accent" else "warn" })
                table.insert(page, { label = "초기화", text = if w.resets_at then stamp(w.resets_at) else "시각 미제공", tone = "muted" })
            end
            if final then
                for _, row in credits do table.insert(page, row) end
            end
        end
    end
    local current = math.clamp(state.page, 1, #pages)
    for _, row in pages[current] do table.insert(rows, row) end
    if #page == 0 and #state.accounts > 0 then
        table.insert(rows, { text = "표시할 계정이 없습니다. 설정에서 확인하세요." })
    elseif #pages > 1 then
        local target = current % #pages + 1
        table.insert(rows, { id = "overview", text = tostring(current) .. " / " .. tostring(#pages),
            actions = { { id = tostring(target), label = if target == 1 then "처음" else "다음" } } })
    end
end

local function controls(state: State, account: Account, rows: { WidgetCardRow })
    local count = #state.accounts
    if count > 1 then
        -- Tern keeps 32 rows, including the selected account's controls and limits.
        local pageSize = 12
        local first = math.floor((state.index - 1) / pageSize) * pageSize + 1
        local last = math.min(first + pageSize - 1, count)
        for i = first, last do
            local item = state.accounts[i]
            table.insert(rows, { id = "detail:" .. item.id, label = item.label,
                text = if item.status ~= "ok" then message(state, item.status) elseif i == state.index then "선택됨" else "",
                tone = if i == state.index then "accent" else nil,
                actions = if i ~= state.index then { { id = "detail", label = "선택" } } else nil })
        end
        if count > pageSize then
            local target = state.accounts[last % count + 1]
            table.insert(rows, { id = "detail:" .. target.id, text = string.format("%d～%d / %d", first, last, count),
                actions = { { id = "detail", label = "다음 목록" } } })
        end
    end
    local buttons: { WidgetCardButton } = {}
    if not state.busy then
        table.insert(buttons, { id = "toggle", label = if account.status == "hidden" then "표시" else "숨기기" })
    end
    table.insert(rows, { id = account.id, label = "계정", text = account.label, actions = buttons })
    if count > 1 then
        local moves: { WidgetCardButton } = {}
        if state.index > 1 then table.insert(moves, { id = "up", label = "앞으로" }) end
        if state.index < count then table.insert(moves, { id = "down", label = "뒤로" }) end
        table.insert(rows, { id = "order:" .. account.id, label = "순서", text = tostring(state.index) .. " / " .. tostring(count), actions = moves })
    end
    if count == 1 and account.status ~= "ok" then
        table.insert(rows, { text = message(state, account.status), tone = "warn" })
    end
end

function card.render(state: State): WidgetView
    local name = if state.provider == "antigravity" then "AGY" else state.title
    if not state.enabled then
        local inactive: { WidgetCardRow } = {
            { id = "service", text = if state.provider == "claude" then "Claude Code 잔여 한도 확인" elseif state.provider == "grok" then "Grok 요금제 잔여율 확인" else "agy로 잔여 한도 확인",
                actions = { { id = "enable", label = "조회 켜기" } } },
        }
        return { text = name .. " · 꺼짐", card = inactive }
    end
    local view = summary(state)
    local rows: { WidgetCardRow } = {}
    view.card = rows
    if state.issue then table.insert(rows, { text = message(state, state.issue), tone = "warn" }) end
    local account = state.accounts[state.index]
    if not account and not state.issue then
        table.insert(rows, { text = if state.busy then "계정 확인 중" else "다음 조회 대기 중" })
    elseif state.issue == "awaiting_statusline" then
        table.insert(rows, { text = "statusLine 명령을 설정하세요." })
        table.insert(rows, { text = if tern.runtime.os == "windows" then "collector.exe claude-statusline" else "collector claude-statusline" })
        table.insert(rows, { text = "첫 응답 후 한도가 표시됩니다.", tone = "muted" })
    end
    if not state.managing then
        overview(state, rows)
        local actions: { WidgetCardButton } = {}
        if not state.busy and tern.now() >= state.refreshAfter then
            table.insert(actions, { id = "refresh", label = if state.statusLine then "다시 읽기" else "새로고침" })
        end
        table.insert(actions, { id = "settings", label = "설정" })
        table.insert(rows, { id = "status", text = if state.busy then "조회 중" else "", actions = actions })
        return view
    end
    table.insert(rows, { id = "status", label = "설정", text = "호스트 " .. state.host,
        actions = { { id = "done", label = "완료" } } })
    if state.provider ~= "codex" and not state.busy then
        table.insert(rows, { id = "service", text = if state.statusLine then "상태줄 · 30초마다 확인" else "자동 조회",
            actions = { { id = "disable", label = if state.statusLine then "표시 끄기" else "조회 끄기" } } })
    end
    if not account then return view end
    controls(state, account, rows)
    local data = account.snapshot
    if not data then return view end
    local current = account.status == "ok"
    local selected = representative(account)
    local page, perPage = state.page, card.perPage
    table.insert(rows, { label = if state.statusLine then "수신" elseif current then "확인" else "이전 결과", text = stamp(data.collected_at) .. " · 호스트 시각" })
    local count = #data.windows
    if count < 2 then return view end
    table.insert(rows, { text = "하단 바에 표시할 한도", tone = "muted" })
    local first = (page - 1) * perPage + 1
    for index = first, math.min(count, first + perPage - 1) do
        local w = data.windows[index]
        local n = remaining(w)
        table.insert(rows, {
            id = account.id .. ":" .. card.key(w), label = limitName(state, w),
            text = percent(n) .. (if n then " 남음" else "") .. (if selected == w then " · 표시 중" else ""),
            tone = if selected == w then "accent" else nil,
            actions = if selected ~= w and current then { { id = "select", label = "표시" } } else nil,
        })
    end
    if count > perPage then
        table.insert(rows, { id = "pages:" .. account.id, text = tostring(page) .. " / " .. tostring(math.ceil(count / perPage)),
            actions = { { id = "more", label = "다음 한도" } } })
    end
    return view
end

return card
