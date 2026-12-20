--!strict
-- A report belongs to the active CLI login or this device, not a set of managed accounts.
local api = require("./api")
export type Provider = {
    id: string, title: string, icon: string, key: string, enabledKey: string,
    localHint: string?, note: string?, manual: boolean?, unit: string?, probe: string?, api: boolean?,
    cli: string, summary: string, login: string?, defaultOn: boolean?, managed: boolean?,
}
local providers: { Provider } = {
    { id = "codex", title = "Codex", icon = "provider-openai", key = "accounts", enabledKey = "codexEnabled",
        cli = "codex", summary = "모델별 한도와 리셋권", managed = true, defaultOn = true },
    { id = "antigravity", title = "Antigravity", icon = "provider-google-antigravity", key = "agyAccounts", enabledKey = "agyEnabled",
        cli = "agy", summary = "모델별 잔여율과 초기화 시각", managed = true },
    { id = "claude", title = "Claude", icon = "provider-anthropic", key = "claudeAccounts", enabledKey = "claudeEnabled",
        cli = "claude", summary = "5시간·주간 한도와 리셋권", managed = true },
    { id = "grok", title = "Grok", icon = "provider-xai", key = "grokAccounts", enabledKey = "grokEnabled",
        cli = "grok", summary = "요금제 잔여율과 초기화 시각", managed = true },
    { id = "amp", title = "Amp", icon = "bolt", key = "ampAccounts", enabledKey = "ampEnabled",
        cli = "amp", login = "amp login", summary = "무료 한도 또는 Agent·Orb 잔여율" },
    { id = "augment", title = "Augment", icon = "layers", key = "augmentAccounts", enabledKey = "augmentEnabled",
        cli = "auggie", login = "auggie login", summary = "남은 크레딧과 결제 주기 종료일" },
    { id = "coderabbit", title = "CodeRabbit", icon = "merge", key = "coderabbitAccounts", enabledKey = "coderabbitEnabled",
        cli = "coderabbit", login = "coderabbit auth login", summary = "리뷰 건수와 다음 초기화 날짜", unit = "reviews" },
    { id = "kiro", title = "Kiro", icon = "terminal", key = "kiroAccounts", enabledKey = "kiroEnabled",
        cli = "kiro-cli", login = "kiro-cli login", summary = "월간·보너스 크레딧 잔여율", manual = true,
        note = "새로고침을 눌러야 V2 /usage를 실행합니다. Kiro에 빈 대화가 남을 수 있습니다." },
    { id = "alibaba", title = "Alibaba Token Plan", icon = "gauge", key = "alibabaAccounts", enabledKey = "alibabaEnabled",
        cli = "bl", login = "bl auth login --oauth", summary = "개인 플랜의 기간별 잔여율" },
    { id = "googleaiultra", title = "Google AI Ultra", icon = "provider-google", key = "ultraAccounts", enabledKey = "ultraEnabled",
        cli = "hermes", probe = "hermes usage --provider google-ai-ultra --json", summary = "코딩 에이전트 월간 잔여율",
        note = "Hermes의 Google 플러그인이 필요합니다. 먼저 터미널에서 키체인 접근을 확인하세요." },
    { id = "higgsfield", title = "Higgsfield", icon = "reel", key = "higgsfieldAccounts", enabledKey = "higgsfieldEnabled",
        cli = "higgsfield", login = "higgsfield auth login", summary = "현재 작업 공간의 남은 크레딧", unit = "credits" },
    { id = "jetbrains", title = "JetBrains AI", icon = "braces", key = "jetbrainsAccounts", enabledKey = "jetbrainsEnabled",
        cli = "IDE Android Studio", summary = "IDE에 기록된 월간 잔여율",
        localHint = "최근 IDE의 한도 파일과 로그에서 사용량을 읽습니다. IDE에서 AI Assistant를 열어 갱신하세요." },
    { id = "windsurf", title = "Windsurf", icon = "wave", key = "windsurfAccounts", enabledKey = "windsurfEnabled",
        cli = "Windsurf", summary = "캐시에 저장된 한도별 잔여율",
        localHint = "기기에 저장한 플랜 캐시만 읽습니다. 최신 값이 필요하면 Windsurf를 먼저 여세요." },
    { id = "opencodego", title = "OpenCode Go", icon = "database", key = "opencodeGoAccounts", enabledKey = "opencodeGoEnabled",
        cli = "opencode-go", summary = "최근 30일의 기기 내 기록 비용", unit = "usd30",
        localHint = "기기의 OpenCode DB에서 Go 사용 기록만 합산합니다. 실제 청구액이나 구독 한도가 아닙니다." },
    { id = "pi", title = "Pi · OMP", icon = "activity", key = "piAccounts", enabledKey = "piEnabled",
        cli = "pi omp", summary = "최근 24시간의 기기 내 토큰 수", unit = "tokens24",
        localHint = "Pi와 OMP의 로컬 세션 파일에서 토큰 수만 집계합니다. 대화 내용은 저장하거나 전송하지 않습니다." },
}
for _, item in api.catalog do
    local id = item[1]
    table.insert(providers, { id = id, title = item[2], icon = "activity", key = id .. "Accounts",
        enabledKey = id .. "Enabled", api = true, cli = "API " .. id, summary = item[3], note = api.help(item) })
end
return providers
