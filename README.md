# Token Jar for Tern (`v0.1.7`)

Token Jar for Tern은 기존 CLI·로컬 위젯 15개와 선택한 공식 API의 한도·잔액·비용을 Tern 호스트 위젯에 보여 주는 플러그인입니다. Rust나 Swift, 별도의 Token Jar 앱은 설치하지 않아도 됩니다.

## 계정별 잔여율

한도와 잔여율이 제공되면 **남은 양(%)**을 표시합니다. 총한도가 없는 서비스는 리뷰 건수, 크레딧, 토큰 수 또는 기록된 비용을 숫자로만 표시합니다.

## 검증 범위와 개인정보

- **테스트 범위**: macOS의 Tern `0.9.58`에서 Codex, Claude, Antigravity의 실계정 사용량을 확인했습니다. Windows와 Linux에서는 가상 계정으로 수집기를 검증했습니다. 두 운영체제의 Tern에서 실계정 조회와 MacBook의 잠자기 복귀 후 자동 갱신은 확인하지 못했습니다.
- **API 키**: 조회를 켠 API만 수집기가 해당 서비스의 전용 환경 변수를 읽습니다. 키와 API 응답은 설정에 저장하지 않습니다. CLI·로컬 위젯에는 이 키가 필요 없습니다.
- **로컬 데이터 최소화**: Claude 연동 폴더(`~/.tern-token-jar-claude`)에는 사용량(%), 초기화 시각, 수신 시각만 저장합니다. 대화 내용이나 인증 정보는 저장하지 않습니다.

## 설치하기

### GitHub에서 한 줄로 설치하기

터미널에서 `tern`과 `git`을 실행할 수 있으면 GitHub 로그인 없이 설치할 수 있습니다. CLI로 조회하는 서비스는 해당 CLI에 먼저 로그인하세요.

설치하면 위젯을 추가하기 전부터 Codex 사용량을 조회합니다. 압축판에서 전환하면 Claude `statusLine`의 수집기 경로가 바뀝니다. 아래 Claude 설정을 확인하세요.

```
tern plugin install github.com/nahwan-kim/tern-token-jar
```

설치한 뒤 `tern plugin list`에 `token-jar 0.1.7`이 나오는지 확인하세요. 기존 설치를 교체해 업데이트할 때만 `--force`를 붙입니다.

저장소 전체와 수집기 6개가 함께 설치됩니다. 플러그인은 호스트의 운영체제와 CPU에 맞는 수집기를 고르고 실행 파일 형식과 SHA-256을 확인합니다. macOS 바이너리는 Developer ID 서명과 공증이 되어 있지 않으므로, 보안 기능에 막히면 진행을 멈추세요.

확인을 마치면 수동 설치는 건너뛰고 [Tern에 위젯 추가하기](#tern에-위젯-추가하기)로 넘어가세요.

## 압축 파일로 수동 설치하기

### 1. 내 환경 확인하고 파일 받기

[GitHub Releases](https://github.com/nahwan-kim/tern-token-jar/releases/tag/v0.1.7)의 `v0.1.7`에서 내 환경에 맞는 **압축 파일 1개**와 `SHA256SUMS`를 새 폴더에 받으세요. `Source code` 파일은 받지 마세요.

터미널이나 PowerShell에서 아래 명령으로 운영체제와 아키텍처를 확인합니다.

- macOS / Linux: `uname -sm`
- Windows PowerShell: `[System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture`

| 확인 결과 | 받을 압축 파일 |
| --- | --- |
| `Darwin arm64` | `token-jar-Darwin-arm64.tar.gz` |
| `Darwin x86_64` | `token-jar-Darwin-x86_64.tar.gz` |
| `Linux aarch64` | `token-jar-Linux-aarch64.tar.gz` |
| `Linux x86_64` | `token-jar-Linux-x86_64.tar.gz` |
| `Arm64` (Windows) | `token-jar-Windows-ARM64.tar.gz` |
| `X64` (Windows) | `token-jar-Windows-AMD64.tar.gz` |

### 2. 압축 풀기 전 파일 검증

다운로드한 폴더에서 아래 명령 중 하나를 실행하세요. 예시 파일명은 실제로 받은 이름으로 바꾸세요. 출력된 해시와 `SHA256SUMS`에서 같은 파일명 앞에 적힌 값이 대소문자를 제외하고 일치해야 합니다. **다르면 설치하지 마세요.**

```bash
# macOS
shasum -a 256 token-jar-Darwin-arm64.tar.gz

# Linux
sha256sum token-jar-Linux-x86_64.tar.gz
```

```powershell
# Windows PowerShell
Get-FileHash .\token-jar-Windows-AMD64.tar.gz -Algorithm SHA256
```

### 3. 새 폴더에 압축 풀고 설치

해시가 일치하면 같은 폴더에서 압축을 풀고 `plugin.toml`이 있는 폴더를 설치하세요. 아래 예시에서 파일명과 설치 경로의 운영체제·CPU를 모두 바꾸세요.

```bash
# macOS 예시
tar -xzf token-jar-Darwin-arm64.tar.gz
tern plugin install ./token-jar/Darwin-arm64
```

```bash
# Linux 예시
tar -xzf token-jar-Linux-x86_64.tar.gz
tern plugin install ./token-jar/Linux-x86_64
```

```powershell
# Windows PowerShell 예시
tar -xzf .\token-jar-Windows-AMD64.tar.gz
tern plugin install .\token-jar\Windows-AMD64
```

설치 후 `tern plugin list`에서 `token-jar 0.1.7`을 확인하세요.

- 업데이트할 때만 새 패키지의 설치 명령 맨 뒤에 `--force`를 붙이세요. 기존 설치본을 교체합니다.
- 삭제하려면 먼저 Claude 상태줄에서 수집기 호출을 제거한 뒤 `tern plugin remove token-jar`를 실행하세요.

## Tern에 위젯 추가하기

Tern 명령 팔레트의 `Token Jar 설정`이나 위젯 팝업 하단의 `Token Jar`를 누르세요. 서비스를 검색하고 `조회 켜기`를 누른 뒤, `위젯 편집`에서 하단 바에 표시할 위젯을 배치하세요. 조회를 꺼도 위젯의 위치는 유지됩니다.

서비스 아이콘 옆에 계정별 **잔여율**이 설정한 순서대로 나란히 표시됩니다. 예를 들어 `82% · 35%`는 첫 계정에 82%, 두 번째 계정에 35%가 남았다는 뜻입니다. 표시할 계정이 하나일 때만 막대와 링에 해당 계정의 잔여율을 표시합니다.

위젯을 클릭하면 계정별로 조회된 모든 한도의 잔여율이 막대와 숫자로 표시됩니다. 초기화 시각은 조회하는 컴퓨터 기준입니다. 한도가 여러 개면 `설정`에서 해당 계정의 `하단 바` 옆 `변경`을 누르고, 원하는 한도의 `바에 표시`를 선택하세요. 하단 바에서 한도를 바꿔도 팝업에는 모든 한도가 남습니다.

`설정`에서 계정 이름 옆의 `↑`와 `↓`로 위치를 바꾸세요. 목록에서 위에 있는 계정이 하단 바에서는 왼쪽에 표시됩니다. `숨기기`는 해당 계정을 조회 대상에서 뺍니다. 다시 보려면 `다시 표시`를 누르세요. Claude 상태줄의 기록은 위젯에서 숨겨도 계속됩니다.

## 서비스별 설정

### 공식 API로 조회하기

CLI·로컬 위젯 15개와 공식 API 위젯 98개를 합쳐 총 113개입니다. API 위젯은 기본으로 꺼져 있습니다. Token Jar 설정에서 서비스 이름이나 `API`로 검색해 대상 상품, 필요한 권한, 전용 환경 변수 이름을 확인하세요. 조회 전용 권한을 우선 사용하세요.

환경 변수는 호스트를 시작하는 환경에서 직접 지정해야 합니다. 이미 실행 중인 호스트는 완전히 종료한 뒤 다시 시작하세요. 기존 탭에서 `export`만 실행해서는 전달되지 않습니다.

| 조회 대상 | Tern 호스트에 지정할 환경 변수 |
|---|---|
| OpenRouter 키 한도 | `TOKEN_JAR_OPENROUTER_KEY` |
| OpenRouter 계정 크레딧 | `TOKEN_JAR_OPENROUTERCREDITS_KEY` |
| MiniMax M Plan 글로벌 | `TOKEN_JAR_MINIMAX_KEY` |
| z.ai 글로벌 | `TOKEN_JAR_ZAI_KEY` |
| Notion AI 개인 | `TOKEN_JAR_NOTION_KEY` |
| Qoder Cloud Agents 개인 (글로벌) | `TOKEN_JAR_QODER_KEY` |
| Windsurf 기업 크레딧 | `TOKEN_JAR_WINDSURFBILLING_KEY` |

- [Notion AI 개인](https://developers.notion.com/reference/notion-agent-apis/retrieve-agent-insights.md)은 UTC 기준 어제 시작한 개인 에이전트 세션의 **사용 크레딧**을 표시합니다. 잔액이나 워크스페이스 전체 사용량이 아닙니다. [개인 액세스 토큰](https://developers.notion.com/guides/connections-and-tokens/personal-access-tokens.md)은 Notion API 권한만 선택해도 본인의 권한으로 작동합니다. 본인 기기에서 워크스페이스 하나에만 사용하고 공유하지 마세요.
- [Qoder Cloud Agents](https://docs.qoder.com/cloud-agents/api/forward/usage/list-identity-usage.md)는 [개인 PAT](https://docs.qoder.com/cloud-agents/api/conventions/authentication.md)(`pt-`로 시작)로 베이징 시각(UTC+8) 기준 어제의 사용 크레딧을 조회합니다. IDE 잔여량이 아닙니다. 집계가 늦어질 수 있습니다. 다음 페이지가 있으면 식별자를 URL로 보내지 않고 합계도 표시하지 않습니다.
- [Windsurf 기업 크레딧](https://docs.devin.ai/desktop/accounts/api-reference/get-team-credit-balance.md)은 Devin Desktop Enterprise의 **크레딧 요금제** 전용입니다. [일간·주간 한도](https://docs.devin.ai/desktop/accounts/quota.md)와 다릅니다. Billing Read 권한만 부여한 서비스 키를 `GetTeamCreditBalance` 읽기 전용 POST의 JSON 본문에만 보냅니다. 하단에는 이번 주기의 추가 크레딧 사용량을 표시합니다. 상세 화면에는 추가 배정량, 좌석당 프롬프트 크레딧, 팀 좌석 수와 주기 종료 시각도 표시합니다. 배정량을 잔액으로 계산하지 않습니다.

OpenCode Console은 최근 7일의 사용량 CSV를 메모리에서 합산합니다. 이름이나 이메일은 표시하거나 저장하지 않습니다. Langdock은 관리자 서비스 키의 `BILLING_API` 권한이 필요합니다. 이 권한은 변경도 허용하므로 키를 따로 관리하세요. 수집기는 청구 모드와 해당 항목을 GET으로만 조회합니다.

일부 위젯은 추가로 `_ACCOUNT`(자원 ID)나 `_SECRET`이 필요합니다.

키는 채팅이나 플러그인·설정 파일에 적지 마세요. 같은 환경에서 시작한 다른 프로세스도 접근할 수 있으므로 신뢰하는 호스트에서만 사용하세요.

설정에서 **조회 켜기**를 누르세요. 하단 바에 표시하려면 **위젯 편집**에서 추가하세요. 인증이나 설정 오류가 나면 고친 뒤 호스트를 다시 시작하세요.

조회에 성공하면 5분마다, Devin Desktop · Windsurf 분석은 1시간마다 새로 고칩니다. 일시 오류가 나면 이전 값을 그대로 보여주며, 부분 결과는 합계로 표시하지 않습니다.

실제 계정으로 API를 검증하지 않았습니다.

### 현재 CLI 계정으로 조회하는 서비스

아래 서비스는 처음에 꺼져 있습니다. 로그인과 계정 전환은 해당 호스트의 공식 CLI에서 합니다. 다른 계정으로 바꾸면 위젯을 새로 고치세요.

| 서비스 | 로그인 | 조회 명령 | 표시 항목 |
| --- | --- | --- | --- |
| Amp | `amp login` | `amp usage` | 무료 한도 또는 구독 한도별 잔여율을 표시합니다. Agent와 Orb 중 하단 바에 표시할 항목을 고를 수 있습니다. |
| Augment | `auggie login` | `auggie account status` | 남은 크레딧과 잔여율, 결제 주기 종료일을 표시합니다. 이 명령을 지원하는 Auggie 0.x와 Node.js가 필요합니다. |
| CodeRabbit | `coderabbit auth login` | `coderabbit usage` | 이번 주기 리뷰 건수를 표시합니다. 사용량 과금 여부와 초기화 날짜는 CLI가 제공할 때만 표시합니다. |
| Kiro | `kiro-cli login` | `kiro-cli chat --no-interactive /usage --v2` | 월간 크레딧과 보너스 잔여율을 구분합니다. 빈 대화가 남을 수 있어 새로고침을 누를 때만 실행합니다. V2를 지원하지 않으면 다른 명령으로 재시도하지 않습니다. |
| Alibaba Token Plan | `bl auth login --oauth` | `bl usage token-plan --output json` | 개인 플랜의 5시간·주간·월간 한도 중 CLI가 반환한 항목만 표시합니다. 팀 좌석 조회는 지원하지 않습니다. |
| Google AI Ultra | Hermes 공식 Google 플러그인에서 로그인합니다. | `hermes usage --provider google-ai-ultra --json` | 코딩 에이전트 공용 월간 잔여율입니다. macOS에서는 백그라운드 조회 중에도 키체인 접근을 요청할 수 있으니 먼저 터미널에서 이 명령을 확인하세요. |
| Higgsfield | `higgsfield auth login` | `higgsfield account status --json` | 선택한 작업 공간의 플랜 크레딧 잔액입니다. 개발자 API 지갑과 다릅니다. |

macOS와 Linux에서는 `~/.local/bin`, `/opt/homebrew/bin`, `/usr/local/bin`, `/usr/bin`에서 실행 파일을 찾습니다. Amp는 `~/.amp/bin`을 먼저 확인합니다. Windows에서는 `.exe` 파일과 사용자 기본 npm 경로의 Auggie와 Higgsfield를 지원합니다.

### 이 기기의 기록으로 조회하는 서비스

`조회 켜기`를 누른 서비스만 Tern 호스트에서 읽습니다. 원격 호스트에 연결했다면 원격 기기 기준입니다. 파일이 없거나 해당 기간에 기록이 없으면 0으로 표시하지 않습니다.

| 서비스 | 읽는 기록 | 표시하는 값 |
| --- | --- | --- |
| JetBrains AI | 최근 IDE의 `AIAssistantQuotaManager2.xml`과 `idea.log`에서 한도 정보를 읽습니다. | 월간 잔여율과 제공되는 충전 잔액을 표시합니다. |
| Windsurf | `state.vscdb`의 `windsurf.settings.cachedPlanInfo`만 조회합니다. | 일간·주간 잔여율 또는 메시지·작업 잔여율을 표시합니다. |
| OpenCode Go | `~/.local/share/opencode/opencode.db`에서 `opencode-go`의 비용을 합산합니다. | 최근 30일의 기록 금액(USD)입니다. 실제 청구액이나 구독 잔여율이 아닙니다. |
| Pi · OMP | 로컬 세션 파일을 읽어 응답에 기록된 토큰 수를 집계합니다. | 최근 24시간의 토큰 수입니다. 대화 내용을 따로 저장하거나 전송하지 않습니다. |

IDE 캐시는 서버보다 오래된 값일 수 있습니다. 먼저 IDE에서 한도를 갱신한 뒤 위젯을 새로 고치세요. 팝업의 `읽음` 시각은 위젯이 파일을 읽은 시각입니다.

### 여러 계정으로 조회하는 서비스

Codex, Claude, Antigravity, Grok은 위젯에서 여러 계정을 관리할 수 있습니다.

위젯의 **설정 → + 계정 추가**를 누르면 새 Tern 탭이 목록 맨 위에 열립니다. 영문·숫자·밑줄·하이픈으로 새 이름을 1～12자 입력하고 공식 CLI에서 로그인하세요. 기존 폴더는 덮어쓰지 않습니다.

**설정 → 이름 변경**에서 계정을 선택하세요. 한글을 포함해 12자까지 입력할 수 있습니다. Enter로 저장하고 Esc로 취소합니다. 비우고 저장하면 원래 이름으로 돌아갑니다. 표시 이름은 이 컴퓨터의 위젯에만 적용되며 로그인 폴더는 바뀌지 않습니다.

**계정 제거**에서 계정을 고르고 새 탭에서 대상 폴더를 확인한 뒤 `yes`를 입력하면 이 컴퓨터의 공식 CLI에서도 로그아웃됩니다. 서비스 계정과 폴더는 삭제하지 않습니다. 위젯에서만 빼려면 **숨기기**를 누르세요.

사용할 서비스의 공식 CLI에 먼저 로그인하세요. 폴더는 Tern 호스트 사용자의 홈 기준입니다. `work`는 추가 계정 이름의 예시입니다. CLI가 관리하는 인증 파일을 다른 계정으로 복사하지 마세요.

macOS와 Linux에서는 `agy`와 `grok`을 `~/.local/bin`, `/opt/homebrew/bin`, `/usr/local/bin`, `/usr/bin` 순서로 찾습니다. Windows에서는 사용자 홈의 `.local\bin`과 `PATH`에서 `.exe` 파일을 찾습니다.

### Codex (남은 양 %)

- 계정별 리셋권 수량과 가장 가까운 만료 시각을 한도와 함께 조회합니다. Codex가 수량을 제공하지 않으면 `확인 불가`로 표시합니다. 위젯에서는 리셋권을 사용하지 않습니다.
- 별도 설정 없이 자동으로 켜지며, 조회에 성공하면 5분마다 새로 고칩니다.
- `codex app-server`를 실행할 수 있도록 `codex`가 `PATH`에 있어야 합니다.
- 기본 폴더 `~/.codex`, `CODEX_HOME`으로 지정한 절대 경로, `~/.codex-work` 같은 추가 폴더를 찾습니다. 현재 활성 계정이 아닌 추가 계정은 파일 인증 방식이어야 합니다.

### Antigravity (남은 양 %)

- 위젯에서 `조회 켜기`를 눌러 직접 켜야 하며, `agy -p /usage`로 조회해 성공 시 5분마다 새로 고칩니다.
- 기본 계정은 macOS에서 키체인을 씁니다. Tern 호스트 환경에 `AGY_CLI_FORCE_FILE_TOKEN_STORAGE=1`을 설정했거나 다른 OS를 쓰면 파일 인증을 사용합니다. 추가 계정은 별도 `HOME`의 파일 로그인 방식(예: `~/.agy-work`)을 사용합니다.

### Grok (남은 양 %)

- 위젯에서 `조회 켜기`를 눌러 직접 켜며, `grok usage --json`으로 조회해 성공 시 5분마다 새로 고칩니다.
- 기본 폴더 `~/.grok`, `GROK_HOME`으로 지정한 절대 경로, `~/.grok-work` 같은 별도 로그인 폴더를 찾습니다.
- 공식 CLI에서 요금제 한도를 반환하지 않으면 잔여율을 표시할 수 없습니다. Grok 실계정 잔여율을 확인하지 못했습니다.

### Claude (남은 양 %)

Claude Code가 리셋권 정보를 제공하면 주간·Fable 리셋권 수량과 가장 가까운 만료 시각을 표시합니다. 수량을 알 수 없으면 `확인 불가`로, 남은 리셋권이 없다고 확인되면 `0개`로 표시합니다. Claude Code `2.1.312`의 `get_usage`는 수량을 제공하지 않아 리셋권이 있어도 `확인 불가`로 나옵니다. 자동 초기화 시각과 리셋권 만료 시각은 다릅니다. 위젯에서는 리셋권을 사용하지 않습니다.

위젯에서 `조회 켜기`를 누르면 Claude Code의 `get_usage`로 5시간·주간 한도를 조회합니다. Fable 등 모델별 주간 한도와 추가 사용량의 비율도 Claude Code가 제공하면 따로 표시합니다. 대화를 열거나 macOS Token Jar 앱을 실행할 필요가 없습니다. 조회에 성공하면 5분마다 갱신합니다.

기본 계정, `CLAUDE_CONFIG_DIR`로 지정한 폴더, `~/.claude-work` 같은 추가 폴더 순으로 확인합니다. 숨긴 폴더는 조회하지 않습니다. 여러 폴더의 `.claude.json`에 같은 계정과 조직이 기록돼 있으면 한 번만 표시하고, 첫 번째 폴더에서 조회에 실패하면 다음 폴더를 사용합니다. 조직이 다르거나 계정 ID를 확인할 수 없으면 따로 조회합니다. 계정과 조직 ID는 비교에만 쓰고 저장하거나 위젯에 보내지 않습니다.

추가 계정이 보이지 않거나 로그인이 필요하면 해당 폴더를 지정해 `CLAUDE_CONFIG_DIR="$HOME/.claude-work" claude auth status`로 확인하세요. 한도 조회에는 `--safe-mode`와 `get_usage`를 지원하는 Claude Code가 필요합니다.

#### 기존 상태줄 방식

Claude Code 실행 파일이나 조회할 프로필을 찾지 못하면 기존 `statusLine` 기록을 읽습니다. 직접 조회에 실패한 계정을 과거 상태줄 값으로 대체하지 않습니다. **기존 상태줄(HUD)이 있으면 아래 예시로 덮어쓰지 마세요.** 같은 표준 입력을 기존 HUD와 수집기 양쪽에 전달하고, 수집기의 표준 출력만 버리도록 기존 명령을 수정하세요.

1. `tern plugin dir`로 Tern 플러그인 폴더의 절대 경로를 확인하세요.
2. 설치 방식에 맞는 실행 파일 경로를 확인하세요. GitHub 설치는 `token-jar/bin/<platform>/collector`(Windows는 `collector.exe`)를 쓰고, 압축 파일 설치는 `token-jar/collector`(Windows는 `collector.exe`)를 그대로 유지합니다.
3. `<platform>` 이름은 `uname -sm`이나 Windows의 `OSArchitecture`(`X64`는 `AMD64`)에 맞춰 `Darwin-arm64`, `Darwin-x86_64`, `Linux-aarch64`, `Linux-x86_64`, `Windows-AMD64`, `Windows-ARM64` 중 하나를 고르세요.
4. 기존 HUD가 없다면 `~/.claude/settings.json`에 아래 `statusLine`을 추가하세요. 아래 예시는 GitHub로 설치한 Apple Silicon 기준 명령(`"/path/to/plugins/token-jar/bin/Darwin-arm64/collector" claude-statusline`)이므로 전체 경로를 환경에 맞게 바꾸고, Windows JSON에서는 슬래시(`/`)를 쓰세요.

```json
{
  "statusLine": {
    "type": "command",
    "command": "\"/path/to/plugins/token-jar/bin/Darwin-arm64/collector\" claude-statusline"
  }
}
```

- **프로필과 표시**: 기본 설정 폴더는 `~/.claude`이며, 계정을 나눌 때는 프로필마다 `CLAUDE_CONFIG_DIR`에 절대 경로를 지정합니다. 상태줄 방식은 `~/.tern-token-jar-claude` 폴더를 30초마다 읽습니다.
- **참고 사항**: Claude Code에서 첫 응답을 받은 뒤에 값이 보일 수 있고, 5시간·주간 한도 항목은 항상 제공되지 않을 수 있습니다. 5분 동안 새 값이 없으면 오래된 상태로 표시됩니다.
