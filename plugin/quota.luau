--!strict
local metrics = require("./metrics")
local api = require("./api")
local providers = require("./providers")
type Window = { group: string, slot: string, used_percent: number?, remaining_percent: number?, minutes: number?,
    resets_at: number?, ends_on: string?, credits: number? }
type Credit = { left: number, expires_at: number?, fable: boolean }
type Snapshot = metrics.Counter & { owner: string?, collected_at: number, windows: { Window }, reset_credits: { Credit }?,
    topup_credits: number?, metrics: { api.Metric }?,
    codex_reset: { left: number, expires_at: number? }? }

export type Account = { id: string, label: string, status: string, snapshot: Snapshot?, preferred: string? }
export type State = {
    title: string, provider: string, enabled: boolean, spec: providers.Provider, single: boolean,
    accounts: { Account }, index: number, page: number, expanded: boolean?,
    busy: boolean, refreshAfter: number, issue: string?, statusLine: boolean?, managing: boolean?,
    removing: boolean?, renaming: boolean?, pending: string?, notice: string?,
}

local messages: { [string]: string } = {
    partial = "일부 결과만 수신 · 합계 미표시",
    missing_key = "API 키 설정 필요",
    missing_account = "조회 대상 ID 필요",
    invalid_config = "환경 변수 형식 확인",
    api_denied = "키와 조회 권한 확인",
    rate_limited = "요청 한도 도달 · 5분 뒤 재시도",
    service_busy = "서비스 일시 오류",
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

local quota = {}

function quota.message(state: State, status: string): string
    if state.provider == "qoder" and status == "partial" then return "다음 페이지 있음 · 합계 미표시" end
    if state.provider == "notion" and status == "api_denied" then return "개인 PAT와 Notion API 권한 확인" end
    if state.provider == "devinlocal" and status == "rate_limited" then return "요청 한도 도달 · 1시간 뒤 재시도" end
    if state.spec.api and status == "unavailable" then return "조회할 값 없음" end
    if state.spec.localHint then
        if status == "missing_data" then return "이 기기에 사용 기록 파일 없음" end
        if status == "unavailable" then return "표시할 사용 기록 없음" end
        if status == "profile_permissions" then return "기록 파일 경로·권한 확인" end
        if status == "invalid_response" then return "사용 기록 형식 확인" end
    end
    if state.statusLine then
        if status == "ok" then return "상태줄 수신 완료" end
        if status == "unavailable" then return "상태줄에 유효한 한도 없음" end
        if status == "profile_permissions" then return "저장된 한도 파일 권한 확인" end
    elseif state.provider == "claude" then
        if status == "login_required" then return "Claude 구독 로그인 확인" end
        if status == "failed" or status == "invalid_response" then return "Claude Code 버전·연결 확인" end
    end
    if status == "missing_cli" then
        return state.spec.cli .. " CLI 없음 · 설치 경로 확인"
    end
    if state.provider == "augment" and status == "unsupported_account" then return "Auggie 0.x에서만 조회할 수 있습니다." end
    if state.provider == "higgsfield" and status == "unsupported_account" then return "Higgsfield에서 작업 공간을 선택하세요." end
    if state.provider == "coderabbit" and status == "unavailable" then return "리뷰 건수 미제공" end
    if state.provider == "grok" and status == "failed" then return "Grok 실행 상태·버전 확인" end
    if status == "login_required" then return state.title .. " 로그인 필요" end
    return messages[status]
end

function quota.canRefresh(state: State): boolean
    local account = state.accounts[1]
    if state.spec.api and account and account.status ~= "api_denied" and api.blocked(account.status) then return false end
    return not state.busy and tern.now() >= state.refreshAfter
end

function quota.remaining(w: Window): number?
    -- Subtract in tenths so 99.9% used leaves 0.1%, not a value just below it.
    return if w.used_percent then (1000 - w.used_percent * 10) / 10 else w.remaining_percent
end

local function percent(n: number?): string
    if not n then return "미제공" end
    if n > 0 and n < 0.1 then return "<0.1%" end
    if n < 100 and n > 99.9 then return ">99.9%" end
    return tostring(math.round(n * 10) / 10) .. "%"
end

function quota.key(w: Window): string
    return w.group .. ":" .. w.slot
end

function quota.stamp(t: number, format: string?): string
    local ok, text = pcall(function() return os.date(format or "%m/%d %H:%M", t) end)
    return if ok and type(text) == "string" then text else "시각 미제공"
end

function quota.representative(account: Account): Window?
    local data = account.snapshot
    if not data then return nil end
    for _, w in data.windows do
        if quota.key(w) == account.preferred then return w end
    end
    return data.windows[1]
end

function quota.canChange(account: Account): boolean
    local data = account.snapshot
    if account.status ~= "ok" or not data or #data.windows < 2 then return false end
    local selected = quota.representative(account)
    for _, w in data.windows do
        if w ~= selected and quota.remaining(w) ~= nil then return true end
    end
    return false
end

function quota.summary(state: State): WidgetView
    if #state.accounts == 0 then
        if state.spec.manual and not state.busy and not state.issue then return { text = "직접 조회" } end
        return { text = if state.issue then "—" else "…" }
    end
    local values: { string } = {}
    local gauge: number? = nil
    for _, account in state.accounts do
        if account.status == "hidden" or account.status == "duplicate" then continue end
        if state.spec.api then
            if account.status == "checking" then return { text = "…" } end
            local items = if account.snapshot then account.snapshot.metrics else nil
            if not items then return { text = quota.message(state, account.status) } end
            return { text = (if account.status == "ok" then "" else "이전 ") .. api.text(items[1]) }
        end
        if account.snapshot and account.status == "ok" then
            local counter = metrics.text(account.snapshot)
            if counter then return { text = counter } end
        end
        local w = quota.representative(account)
        local n = if w then quota.remaining(w) else nil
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

function quota.limitName(state: State, w: Window): string
    local group = w.group:gsub("^Group (%x%x%x%x%x%x).*$", "그룹 %1")
    local period = metrics.period(w.slot, w.minutes)
    return if group == "" or group == state.title then period else group .. " " .. period
end

function quota.gauge(w: Window, segments: number): string
    local n = quota.remaining(w)
    if not n then return percent(n) end
    local filled = math.round(n * segments / 100)
    if n > 0 and n < 100 then filled = math.clamp(filled, 1, segments - 1) end
    return string.rep("█", filled) .. string.rep("░", segments - filled) .. "  " .. percent(n)
end

local function creditRows(data: Snapshot): { WidgetCardRow }
    local summary = data.codex_reset
    if summary then
        local text = tostring(summary.left) .. "개"
        local expiry = summary.expires_at
        if expiry and expiry > os.time() then
            text ..= (if summary.left > 1 then " · 첫 만료 " else " · 만료 ") .. quota.stamp(expiry)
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
            if firstExpiry then text ..= " · " .. (if differentExpiry then "첫 만료 " else "만료 ") .. quota.stamp(firstExpiry) end
            table.insert(rows, { label = if fable then "Fable 리셋권" else "주간 리셋권", text = text })
        end
    end
    if #rows == 0 then table.insert(rows, { label = "리셋권", text = "0개", tone = "muted" }) end
    return rows
end

function quota.overview(state: State, rows: { WidgetCardRow })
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
        local heading: WidgetCardRow = { label = item.label, text = if current and data then quota.stamp(data.collected_at, "%H:%M") .. " 확인" else quota.message(state, item.status),
            tone = if current or item.status == "checking" then "muted" else "warn" }
        if not data or item.status == "checking" then
            reserve(1)
            table.insert(page, heading)
            continue
        end
        if data.metrics then
            if not current then heading.label = quota.stamp(data.collected_at) .. " 기준" end
            table.insert(page, heading)
            for _, metric in data.metrics do
                reserve(1 + (if metric.ends_at then 1 else 0) + (if metric.resets_at then 1 else 0))
                table.insert(page, { label = metric.label, text = (if current then "" else "이전 ") .. api.text(metric),
                    tone = if current then "accent" else "warn" })
                if metric.ends_at then table.insert(page, { label = "만료", text = quota.stamp(metric.ends_at), tone = "muted" }) end
                if metric.resets_at then
                    local label = if state.provider == "windsurfbilling" then "주기 종료" else "초기화"
                    table.insert(page, { label = label, text = quota.stamp(metric.resets_at), tone = "muted" })
                end
            end
            continue
        end
        if current and metrics.rows(data, page) then continue end
        if state.spec.localHint then
            heading.label = "IDE 캐시"
            heading.text = quota.stamp(data.collected_at, "%H:%M") .. " 읽음"
        end
        local selected = quota.representative(item)
        if current and selected and #data.windows > 1 then
            heading.text = "하단 바 · " .. quota.limitName(state, selected)
        end
        local hasCredits = state.provider == "codex" or (state.provider == "claude" and data.reset_credits ~= nil)
        local credits: { WidgetCardRow } = if hasCredits and current then creditRows(data) else {}
        if data.topup_credits then table.insert(credits, { label = "충전 잔액", text = tostring(data.topup_credits) .. " 크레딧" }) end
        local step = math.floor((27 - #credits) / 2)
        for first = 1, #data.windows, step do
            local last = math.min(first + step - 1, #data.windows)
            local final = last == #data.windows
            reserve(1 + 2 * (last - first + 1) + (if final then #credits else 0))
            table.insert(page, heading)
            for i = first, last do
                local w = data.windows[i]
                local text = quota.gauge(w, 10) .. (if quota.remaining(w) then " 남음" else "")
                table.insert(page, { label = quota.limitName(state, w), text = if current then text else "이전 " .. text,
                    tone = if current then "accent" else "warn" })
                if w.credits then
                    table.insert(page, { label = "남은 크레딧", text = metrics.digits(w.credits) })
                end
                if w.ends_on then
                    if i < last and data.windows[i + 1].ends_on == w.ends_on then continue end
                    table.insert(page, { label = "주기 종료", text = w.ends_on, tone = "muted" })
                elseif w.resets_at or not state.single then
                    table.insert(page, { label = "초기화", text = if w.resets_at then quota.stamp(w.resets_at) else "시각 미제공", tone = "muted" })
                end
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

return quota
