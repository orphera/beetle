# AGENTS.md — Beetle 개발 가이드 및 아키텍처 불변식

이 문서는 모든 AI 에이전트와 기여자가 작업 세션 시작 시 반드시 준수해야 하는 고정 아키텍처 규칙, 불변식, 의존성 정책, 코드 스타일 가이드라인입니다.

> 할 일은 [docs/TASKS.md](docs/TASKS.md)에 있습니다: 활성 마일스톤과 아직 마일스톤에 넣지 않은 백로그(`B` 번호). 세션을 시작할 때 먼저 확인합니다.

---

## 1. 핵심 철학 (Core Philosophy)

1. **바이너리 크기가 최우선 (Binary Size First)**: 런타임 최적화보다도 바이너리 크기 다이어트를 우선순위로 둡니다. 불필요한 크레이트 도입은 절대 금지합니다. (목표: 개별 실행 파일당 < 1 MB)
2. **독립 실행 (All Batteries Included)**: 외부 런타임(GPU 드라이버 셰이더 컴파일러, 코덱 팩, C++ 런타임 DLL) 의존 없이 단일 정적 바이너리로 구동되어야 합니다.
3. **결정론적 판정 (Deterministic Judgement)**: 오디오 하드웨어 샘플 클럭을 단일 진실 기준으로 삼아 프레임 드랍이나 렉이 발생해도 판정 오차가 누적되지 않아야 합니다.
4. **논블로킹 UI (Non-Blocking UI Experience)**: 무거운 파일 I/O나 오디오 디코딩 시 UI 이벤트 루프가 멈추지 않고 항상 부드러운 화면과 프로그레스를 유지해야 합니다.

---

## 2. 아키텍처 불변식 (Architectural Invariants)

이 규칙들은 어떤 리팩토링이나 기능 추가 시에도 절대 훼손되어서는 안 됩니다.

- **[INV-1] 오디오 클럭 마스터 (Audio Clock as Master Time)**
  - 판정(`JudgeEngine`) 및 렌더링 노트 위치 계산은 오직 `AudioClock::current_time_seconds()` / `current_samples()`만을 기준으로 합니다.
  - 렌더러의 `dt`나 OS 프레임 타이머로 노트를 전진시키지 않습니다.

- **[INV-2] 오디오 콜백 스레드 락프리 & 무할당 (Zero-Allocation & Lock-Free Audio Callback)**
  - `cpal` 오디오 콜백 함수 내부에서는 `Mutex`, `RwLock`, `std::sync::mpsc`, 채널 등 블로킹 동기화 객체를 사용할 수 없습니다.
  - 오디오 콜백 내부에서는 `Vec::new()`, `Box::new()`, `format!()` 등 어떠한 힙 할당도 발생해서는 안 됩니다.
  - 통신은 반드시 사전 할당된 SPSC 락프리 링버퍼(`rtrb`)로만 수행합니다.

- **[INV-3] 사전 PCM 디코딩 (Pre-decoded PCM Soundbank)**
  - 플레이 도중 WAV/OGG 파일 디코딩을 수행하지 않습니다. 곡 로딩 시점에 전체 키음을 메모리에 PCM 버퍼로 적재합니다.

- **[INV-4] 3-스레드 분리 모델**
  - **오디오 스레드**: 믹싱 및 `AudioClock` 누적 전용.
  - **로직/입력 스레드** (`raw_input.rs`, `lane_logic.rs`): Raw Input으로 키를 받아 도착 시각을 찍고, 수동 플레이를 판정하고, 키음을 오디오 엔진의 두 번째 큐로 바로 내고, 미스를 처리합니다. 판정 시각은 키가 도착한 순간의 오디오 클럭(`AudioClock::time_at`)입니다. 판정 호출은 락프리 큐로 렌더에 보내고, 렌더는 자기 엔진 사본에 같은 호출을 합니다 (ADR-028).
  - **렌더 스레드** (메인, winit): 메뉴·IME·핫키 입력, 화면 전이, Direct3D 11 단일 렌더러(OS 시스템 DLL 직접 FFI) 기반 프레임 그리기. 수동 플레이 판정은 직접 하지 않고 로직 스레드의 호출만 재생합니다(오토플레이·리플레이와 입력 스레드가 없을 때만 프레임 틱에서 판정). 하드웨어 어댑터가 없으면 WARP로 동일 파이프라인을 실행합니다. 소프트웨어 렌더러나 화면별 이중 구현을 다시 도입하지 않습니다 (ADR-026, Windows 전용).

- **[INV-5] 비동기 백그라운드 I/O & 논블로킹 UI**
  - 대용량 파일 복사, 압축 해제, 디렉터리 패킹, 다수 키음 디코딩은 메인 UI 스레드를 블로킹하지 않고 백그라운드 Worker 스레드로 위임합니다.
  - UI는 `AppScreen::Loading` 또는 회전 스피너를 통해 60 FPS 무중단 상태를 유지합니다.

- **[INV-6] 패키징 바이트 단위 결정론 (Deterministic Packaging)**
  - `bms-package` 빌드 시 엔트리는 항상 사전식(Lexicographical)으로 정렬되며, 고정된 에포크 타임스탬프(`1980-01-01 00:00:00`)와 정규화된 JSON을 사용하여 동일 입력에 대해 언제나 바이트 단위로 동일한 `.bmsp` 아카이브를 생성합니다.

- **[INV-7] 프레임마다 다시 만들지 않기 (No Per-Frame Rebuilds)**
  - 그리기 경로(`present.rs`, `beetle-render`의 `screens/`)에서는 곡 라이브러리 전체를 훑거나, 색인(`HashMap` 등)을 만들거나, 목록의 모든 행을 새로 만들지 않습니다. 이런 값은 원본(목록, 기록, 곡)이 바뀔 때 한 번 만들어 `AppState`에 넣어 두고, 프레임은 그것을 읽기만 합니다 (예: `AppState::course_views`, `recompute_entries`에서 갱신).
  - 반복 안에서 전체 라이브러리 색인을 만드는 일도 피합니다. 색인은 한 번 만들어 같이 씁니다 (예: `course_play::SongLookup`).
  - 행 수는 작게 가정하지 않습니다. 디스크 코스 표처럼 수백 행인 목록이 있습니다. 2026-10-26, 코스 행을 매 프레임 행마다 라이브러리 색인부터 다시 만들어 디스크 코스 표에 들어가면 코어 하나가 계속 바빴습니다(3d5b190에서 수정).

---

## 3. 의존성 정책 (Dependency Policy)

새로운 크레이트를 추가하기 전에는 반드시 대체 방안(표준 라이브러리 직접 구현)을 먼저 검토해야 합니다.

### 🚫 금지 라이브러리 목록 (Forbidden Crates)
- **GPU / 셰이더 관련**: `wgpu`, `vulkano`, `glow`, `glium`, `ash`, `pixels` (beetle-app은 OS 내장 Direct3D 11 직접 FFI만 사용 — ADR-026)
- **무거운 오디오 라이브러리**: `rodio`, `kira`, `soloud` (cpal + 자체 믹서 유지)
- **무거운 파서/정규식**: `regex`, `nom`, `pest`, `combine` (BMS 파서는 순수 문자열 조작으로 작성)
- **폰트 래스터라이저**: `freetype`, `rusttype`, `cosmic-text` 등 범용/GPU 연동 래스터라이저는 금지. 예외적으로 `fontdue`(순수 Rust, GPU/셰이더 의존 없음)는 임베디드 서브셋 폰트(Latin + 조요칸지 일본어 + 상용 한글) 렌더링 전용으로 허용 — 전체 글립 세트가 아닌 실사용 범위로 서브셋팅된 폰트 파일만 내장하며, 바이너리 크기 예산 초과 여부를 항상 측정하고 문서화해야 함(2026-10-03 기준 폰트 에셋 합계 약 1.55MB, <1MB 목표를 의도적으로 초과한 결정사항 — docs/plans/2026-10-03-pulse-redesign.md 참고). 2026-12-05부터 폰트는 빌드할 때 deflate로 압축해 넣고(`beetle-render/build.rs`) 처음 쓸 때 풉니다(`text::kr_bytes`·`jp_bytes`, 약 9 ms): 실행 파일 속 크기 약 0.82MB
- **데이터베이스**: `sqlite`, `rusqlite`, `sled`, `rocksdb` (간단한 바이너리/텍스트 플랫 파일 포맷 사용)
- **무거운 직렬화**: 핫패스에서의 `serde_json` 남발 금지

### 허용된 핵심 크레이트
- `cpal` (오디오 I/O)
- `rtrb` (실시간 락프리 SPSC 링버퍼)
- `hound` (WAV 디코더)
- `lewton` (선택적 OGG Vorbis 디코더)
- `tiny-skia`, `softbuffer` (`bpm-gui` 전용 — `beetle-app` 렌더링에는 사용하지 않음, ADR-026)
- `winit` (윈도우 및 이벤트)
- `zip` (패키지 컨테이너 - `deflate` 기능만 최소 활성화)
- `serde`, `serde_json` (패키지 Manifest 및 Registry 직렬화)

---

## 4. 모듈 책임 분리 원칙

- `crates/bms-hash`: SHA-256과 MD5만 담은 의존성 없는 작은 크레이트입니다. 차트 식별(`beetle-core`)과 패키지 체크섬(`bms-package`)이 함께 씁니다.
- `crates/beetle-core`: 순수 알고리즘 크레이트로 OS API, 창, 오디오 하드웨어 의존성이 없습니다.
- `crates/beetle-audio`: cpal 기반 오디오 I/O, PCM 버퍼링, 락프리 믹서(샘플 단위 예약 재생, 다른 스레드용 두 번째 큐 `SampleTrigger`) 및 콜백 사이를 보간하는 마스터 클럭을 다룹니다.
- `crates/beetle-render`: Direct3D 11 기반 2D 배치 렌더러(단일 아틀라스, UI 스프라이트 + 글리프)로 그리며 입력을 직접 폴링하지 않습니다. 기본 스킨 에셋은 외부 파일 없이 코드로 생성합니다. 화면은 `screens/`에 있고, 한국어 문자열은 `strings.rs` 표 한 곳에 모으며(모든 글자가 내장 폰트에 있는지 테스트), 클릭 영역은 `hit.rs`의 `HitId`로 기록합니다. 색은 `theme.rs` 토큰만 씁니다.
- `crates/beetle-app`: 게임 루프, 화면 상태 전이(`Title`, `SongSelect`, `Loading`, `Gameplay`, `Result`, `KeyConfig`, `Settings`) 및 입력 통합을 담당합니다. 타이틀(`Title`)은 시작 시 곡 목록 읽기가 끝난 뒤 부팅(`Boot`) 다음에 나오는 메뉴 화면으로, 플레이 방식(프리 플레이 / 코스)을 고릅니다. 콘텐츠 출처(서재 / CS 디스크)는 선곡 화면 필터 줄의 탭(F6)이고, 둘 다 `folders.rs`의 `PlayStyle`·`ContentSource`로 트리를 나눕니다(B9). 선곡 루트에서 ESC는 타이틀로 돌아갑니다(`devtools::title_after_boot`: CLI 채보 경로나 개발용 캡처·자동 플레이 환경 변수가 있으면 건너뜀). 그림은 `beetle-render`의 `screens/title.rs`, 항목 처리는 `handlers/title.rs`에 있습니다. 옵션 목록(플레이 옵션 패널, 설정 화면)은 `options_table.rs`의 표 한 곳에서 그리기와 입력을 함께 처리합니다. 선곡 폴더 트리·곡 묶음·필터는 `folders.rs`·`filters.rs`(순수 모델), 키와 마우스는 `handlers/`에서 같은 이름 있는 함수를 부릅니다. `ime.rs`는 검색창 IME, `calibration.rs`는 판정 오프셋 측정, `transition.rs`는 화면 전환과 토스트를 맡습니다. `install.rs`는 창에 놓인 곡을 워커 스레드에서 넣습니다(`bms-package-manager::add`: 압축 파일·`.bmsp`는 설치, 폴더는 `library.dat`에 연결). `single_instance.rs`는 두 번째 실행이 경로를 첫 창에 넘기는 단일 인스턴스, `file_assoc.rs`는 설정의 `.bmsp` 파일 연결(HKCU), `shell.rs`는 셸 실행(탐색기 열기, 고급 도구 `bpm-gui.exe` 실행), `song_menu.rs`는 선곡 화면 곡 메뉴(폴더 열기·삭제·버전·숨기기, `hidden.dat`)입니다. `song_folders.rs`는 첫 실행 안내의 "기존 BMS 폴더 연결"과 설정의 "곡 폴더" 목록입니다(폴더 선택 대화상자는 `bms-package-manager::file_dialog`, 고른 폴더는 `install.rs` 큐로 연결). `raw_input.rs`는 입력/로직 스레드(Raw Input, 도착 시각), `lane_logic.rs`는 그 스레드가 하는 수동 플레이 판정입니다(ADR-028). `course_play.rs`는 코스·단위인정 플레이(곡 이어 치기, 게이지 이월, 다음 곡 미리 읽기, `courses.dat` 기록)이고, 순수 모델은 `beetle-core`의 `course.rs`입니다(docs/plans/2026-10-26-course-dan-plan.md). `arrange.rs`는 플레이 옵션의 "편곡"(켜면 채보가 4K·6K·8K로 편곡되어 열림, 설정 키는 `arrange*`)이고, `arrange_chart.rs`는 GFDM이 아닌 채보(BMS·IIDX·pop'n, 더블 플레이는 양쪽 노트를 한 벌의 레인에 모음)를 로더에서 파싱한 뒤 편곡합니다(`chart-arrange`, 편곡 채보의 id는 원본 id와 편곡된 노트로 만듦).
- `crates/chart-arrange`: 의존성 없는 편곡입니다(B29). 채보의 노트를 4K·6K·8K 레인에 다시 놓습니다(피처·시드, 키 `<N>k+...`, 프리셋과 `auto`, 빔 탐색). 채보 형식은 모르고, 호출하는 쪽이 노트 묶음(`Group`, `Note`)을 주고 노트마다 레인을 받아 자기 채보에 적습니다. 입력의 종류는 `Source`(GFDM 드럼, 기타·베이스, 그 밖의 키보드 채보 `Keys`)이고, 롱노트(`Note::hold_ms`)는 끝날 때까지 레인을 잡습니다. 레인을 못 받은 노트는 자동 소리로 납니다. 피처 `nn`(`nn.rs`)은 사람이 만든 채보로 학습한 작은 신경망이 시드로 레인을 뽑는 편곡입니다(가중치 `nn_weights.rs`는 생성 파일, 모델을 바꾸면 키 이름도 바꿈(지금 `nn5`), docs/plans/2026-11-21-arrange-nn-plan.md). 키보드 채보는 노트의 `origin`(원본 레인)을 입력으로 받아 원본의 움직임과 되돌아오는 프레이즈를 따름(B40). 4K·6K는 키음도 들음(B41: `sound.rs`가 키음마다 크기·밝기·저음·길이를 재고, 앱 로더는 편곡 전에 키음을 디코드). 8K 바깥 레인은 트리거 자격(`trig_ok`: 드럼 스네어·심벌·강박 킥, 키보드 박 위·큰 소리)이 있는 노트만(B43). 드럼 심벌·IIDX 스크래치는 트리거로 우선(`trig_pref`, B44). 프리셋 "곡 구성"(`sect`, B45·B46)은 곡을 네 마디 프레이즈로 나눠 트리거 양·필인을 정하고, 드럼은 탐색 없이 악기마다 고정 레인(`sect_drums`). 신경망 롱 트리거는 끔(`SIDES_ON`). 프리셋 "패턴"(`pat`, `pattern.rs`, B47)은 반 마디 청크 단위로 짭니다: 앞에 나온 소리는 같은 레인, 같은 리듬은 모양을 옮기고, 새 청크는 패턴으로 놓은 뒤 규칙(연타·롱노트·억지 따닥이)으로 고침(`examples/pattern_eval.rs`가 사람 채보와 비교). `pat`에 `voc`(B55)를 붙이면 바쁜 청크를 패턴 어휘(계단·트릴·겹계단·동치트릴 등, docs/specs/arrange_pattern_vocabulary.md)로 놓고 되풀이를 좌우 반전으로도 변주함. 8K 키보드 채보에 `pat`과 `dbl`(B54, `double.rs`)을 붙이면 단타 일부에 소리 없는 두 번째 노트를 더하고, 트리거 계획이 양쪽 트리거로 치는 느린 흐름(L+R)에는 그 밑 본 레인 화음·계단까지 노트를 더함(`added_notes`가 노트 목록을 돌려주고 호출하는 쪽이 그룹에 더해 편곡, 앱은 `arrange_chart.rs`에서 키음 없는 노트로 적음). 프리셋 "패턴"은 `pat+tl+voc+dbl`(4K·6K는 `pat+voc`). `rule`(B39)을 붙이면 신경망 점수에서 규칙 비용(빠른 연타·한 손 몰림·같은 쪽 트리거)을 빼며 빔 탐색으로 고름(`nn::arrange_mixed`, 앱 프리셋 "신경망+규칙"; 8K 트리거 좌우는 두 방식 모두 직전과 반대쪽 70%). 8K 신경망 편곡은 `side.rs`가 DJMAX 사이드 트랙을 흉내 낸 롱 트리거를 넣음(`arrange_with_sides`가 `Side`를 돌려주고 호출하는 쪽이 롱노트 끝을 적음). 프리셋 "복사"(`cp`, `copy.rs`)는 사람 채보 모음에서 리듬(박 안 위치·동시 노트 수)이 같은 마디·반 마디·4분의 1·8분의 1 조각을 찾아 레인을 그대로 가져옴(TCP 방식, docs/specs/chart_generation_research.md). 앞 조각에 바로 이어지는 조각을 먼저 고르고, 다른 소리로 8분 안에 같은 레인을 다시 치는 조각은 피함(키보드 채보는 소리를 악기와 음 높이로 가리고 더 세게 피함). 6K·8K 키보드 채보는 단타가 원본 레인과 같은 방향으로 움직이는 조각을 고름(`contour`). 채보 모음 자체는 저장소에 넣지 않고, 세 채보 이상이 함께 쓰는 조각과 다섯 번 이상 나온 이음 통계만 모델로 내보내 크레이트에 넣음(`src/copy_model.bin`, 약 160KB, `examples/copy_export.rs`가 채보 모음에서 만듦; 모델을 바꾸면 빌드 표식도 바뀜). `copy::load_default`가 앱과 디스크 플러그인에서 각자 이 모델을 읽고, `BEETLE_COPY_DB`가 채보 모음 텍스트를 가리키면 그것을 씀(측정용). GFDM 드럼 8K는 트리거에 심벌·필을 보내고 하이햇은 덜 보냄(`drum_fit`). 프리셋 "의도"(`int`, `intent.rs`, B58)는 8K 키보드 채보에서 건반이 부르고 트리거가 대답함: 키음의 음 높이와 맑기(`sound.rs`의 YIN, `PITCH`·`CLARITY`)로 음이 분명한 소리는 건반에 높을수록 오른쪽(두 성부면 손을 나눔), 음 없는 소리와 선율 사이 낮은 찍기는 트리거(악기마다 네 마디 동안 한쪽, 가장 많이 대답하는 악기가 프레이즈마다 왼쪽·오른쪽을 번갈아, 건반이 치는 때는 건반 반주로), 드럼 롤은 트리거 트릴, 8분보다 빠른 단타 줄기는 양손 번갈아, 박을 지키는 악기와 건반과 겹치는 대답은 선율이 덜 쓰는 건반에 악기마다 한 건반(엇갈리는 악기는 다른 손), 곡 앞부분은 대답이 가벼움, 다른 소리가 한 건반을 8분마다 넷 넘게 이으면 옆 건반으로, 다른 소리가 8분 안에 친 건반이면 같은 손에서 음이 가는 쪽 옆 건반으로. 그 밖의 레인 수·GFDM은 `auto`(docs/plans/2026-12-10-intent-arrange-plan.md). 프리셋 "원본"(`orig`, `orig.rs`)은 원본 키보드 채보의 레인을 순서 그대로 옮김: 7키는 6K·8K로, 5키는 6K로(곡 전체에 맵 하나, 이웃 건반이 한 레인을 나눔, 충돌은 가까운 빈 레인으로). 8K 트리거는 스크래치, 화음의 양 끝 건반, 강박 큰 화음의 양쪽. 그 밖의 채보와 4K는 "복사"로 짬(docs/plans/2026-12-09-original-arrange-plan.md). 키보드 채보는 탐색과 패턴 모두 한 손 트릴과 앵커가 길어지지 않게 하고(`hand_trills`), 탐색도 8분 안에 같은 소리는 제 레인으로 다른 소리는 다른 레인으로 보내며, 4K의 빠른 화음 줄기는 한 손씩 번갈아(12 34) 놓음, 패턴은 손마다 세 건반이면 한 손이 셋을 다 잡지 않게 하고 앵커를 피하며, 같은 소리(같은 악기의 같은 음, `intent::voices`)는 8분 안이면 제 레인으로, 다른 소리는 그 레인을 피함(B59, `crates/beetle-app/examples/arrange_eval.rs`가 결함을 잼). GFDM 편곡 결과는 기록의 열쇠라 바이트 단위로 유지합니다. `cs-disc`(GFDM)와 `beetle-app`(`arrange_chart.rs`: BMS·IIDX·pop'n)이 씁니다.
- `crates/source-api`: 앱이 직접 읽지 않는 곡 출처(게임 디스크, 다른 게임의 데이터)를 읽는 플러그인과의 경계입니다(B52). 의존성이 없고 형식은 모릅니다. 트레이트 `SourceReader`(대상 주장 `claims`, 출처 열기, 채보 열기, 편곡 키 `arranged_key`·`is_arranged`) → `Source`(채보 목록과 BMS 텍스트·난이도 이름 체계 `Difficulties`, 곡 이름 그림과 그 모양 `banner`·`row_title`, 코스 표) → `SourceChart`(네이티브 채보, BMS, 소리 PCM, 영상, 스테이지 그림)와 평범한 데이터 타입만 있습니다. 앱은 채보 키의 모양으로 게임을 짐작하지 않고, 보여 줄 방식은 플러그인이 알려 줍니다. 플러그인은 `plugin.rs`의 C ABI 함수 세 개(`beetle_source_abi`·`beetle_source_call`·`beetle_source_free`)와 `wire.rs`의 바이트로만 이야기하고, 그 형식을 바꾸면 `ABI_VERSION`을 올립니다. 앱은 `sources.rs`에서 `beetle_*.dll` 이름의 플러그인을 모두 불러오고(`BEETLE_PLUGIN_DIR`, 실행 파일 옆 `plugins`, 실행 파일 폴더, 한 폴더 위 순서), 라이브러리 항목 중 폴더가 아닌 것(파일·드라이브, `bms_package_manager::is_source_entry`)을 그것을 주장하는 플러그인에 보냅니다(`reader_for`). 없으면 그 항목은 아무것도 나열하지 않습니다. 출처의 채보 주소는 `disc:<출처>::<키>` 그대로이고, 로더는 `loader/disc.rs` 하나입니다. 드라이브 문자·광학 드라이브 목록은 `bms-package-manager`의 `library.rs`에 있습니다.
- 게임 디스크 플러그인(`beetle_disc.dll`)은 이 저장소 밖의 비공개 저장소에 있습니다(B52). 이 저장소는 `source-api`의 경계만 알고, 플러그인 없이도 빌드·테스트됩니다.
- `crates/mpeg-video`: 의존성 없는 MPEG-1/2 비디오 디코더(프로그램 스트림 분리 포함)입니다. `beetle-render`의 BGA 플레이어가 `.mpg`(내용으로 판별)를 이것으로 재생하고, 그 밖의 형식은 Media Foundation을 씁니다. Windows의 MPEG-2 디코더는 Store의 선택 확장이라 기대할 수 없기 때문입니다. 실행 파일 증가분 약 39KB(2026-10-23).
- `crates/bms-package`: 단일 패키지(`.bmsp`) 포맷, Manifest, 결정론적 패커 및 안전한 리더를 다룹니다.
- `crates/bms-package-manager`: 로컬 저장소(`packages/`), `registry.json`, 원자적 설치, 다중 버전 관리 및 `bpm` CLI를 담당합니다.
- `crates/bpm-gui`: 독립형 경량 데스크톱 패키지 관리 GUI 애플리케이션입니다.

---

## 5. 빌드 및 검증 명령

```bash
# 전체 워크스페이스 타입 체크
cargo check --workspace

# 전체 테스트 실행
cargo test --workspace

# 릴리스 빌드 (바이너리 크기 최적화)
# .cargo/config.toml이 MSVC 타깃을 정적 CRT(+crt-static)로 링크하므로 실행 파일은 VCRUNTIME140.dll 등 C++ 런타임 DLL을 가져오지 않습니다 (원칙 2). 이 설정을 지우지 마세요.
cargo build --release

# 바이너리 파일 크기 확인 (PowerShell)
Get-Item .\target\release\beetle-app.exe, .\target\release\bpm-gui.exe, .\target\release\bpm.exe | Select-Object Name, Length
```

### 커밋 전 게이트 (Pre-commit Gate)

- 커밋 전에 반드시 `cargo fmt --all`을 실행합니다. 포맷으로 생긴 변경분은 해당 작업 커밋에 함께 포함하거나, 포맷 전용 커밋(`style: apply cargo fmt ...`)으로 분리합니다.
- 포맷 검사만 필요할 때는 `cargo fmt --all -- --check`로 차이가 없는지 확인합니다.

---

## 6. 문서 작성 및 링크 참조 규칙 (Documentation & Path Policy)

- **로컬 머신 절대 경로 노출 절대 금지**: 모든 Markdown 문서(`docs/`, `AGENTS.md`, `README.md` 등)에는 개발자 로컬 머신의 절대 경로(`C:/Users/...`, `file:///...`, `/home/...`, `/Users/...`)를 절대로 기재하거나 노출하지 않습니다.
- **상대 경로(Relative Path) 사용 원칙**: 저장소 내 파일 참조 시 반드시 프로젝트 루트 기준 상대 경로(예: `docs/specs/bms_package.md`, `crates/beetle-core/src/lib.rs`) 또는 마크다운 상대 링크(예: `[bms_package.md](specs/bms_package.md)`, `[tasks_milestone_1.md](archive/tasks_milestone_1.md)`)를 사용합니다.
