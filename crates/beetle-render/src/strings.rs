//! User-visible beetle-app strings in Korean, English, and Japanese.
//!
//! One table, grouped by screen. Terms the BMS / rhythm-game scene keeps in
//! English stay English: judge names, ranks, clear lamps, gauge and modifier
//! names, LN / CN / HCN, BPM, mode labels, difficulty names and key names.
//! Strings with values are templates with `{}` placeholders filled by [`fill`]
//! (or by the small `fn`s below), so every character a user can see lives in
//! this file and the coverage test below can check it against the embedded
//! Korean font (`text::kr_bytes`). A missing syllable would fall back to GDI.

// Accessors are named like the Korean-era constants (`WORDMARK()`), so the
// call sites read the same as before.
#![allow(non_snake_case)]

use std::sync::atomic::{AtomicU8, Ordering};

/// Replaces each `{}` in `template` with the next value, in order.
pub fn fill(template: &str, values: &[&str]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    let mut values = values.iter();
    while let Some(at) = rest.find("{}") {
        out.push_str(&rest[..at]);
        out.push_str(values.next().copied().unwrap_or(""));
        rest = &rest[at + 2..];
    }
    out.push_str(rest);
    out
}

/// The UI languages. Korean is the source language and the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Lang {
    Ko = 0,
    En = 1,
    Ja = 2,
}

/// The language every string accessor reads. Set once at startup and when
/// the Settings language row changes.
static LANG: AtomicU8 = AtomicU8::new(Lang::Ko as u8);

/// Sets the language of every string accessor from now on.
pub fn set_lang(lang: Lang) {
    LANG.store(lang as u8, Ordering::Relaxed);
}

/// The language the string accessors currently return.
pub fn lang() -> Lang {
    match LANG.load(Ordering::Relaxed) {
        1 => Lang::En,
        2 => Lang::Ja,
        _ => Lang::Ko,
    }
}

impl Lang {
    /// Every language, in the order the Settings row cycles them.
    pub const ALL: [Lang; 3] = [Lang::Ko, Lang::En, Lang::Ja];

    /// The value kept in the config file (`language=KO`).
    pub fn code(self) -> &'static str {
        match self {
            Lang::Ko => "KO",
            Lang::En => "EN",
            Lang::Ja => "JA",
        }
    }

    /// Reads a config value or an `BEETLE_LANG` value, in any letter case.
    pub fn from_code(code: &str) -> Option<Lang> {
        Lang::ALL
            .into_iter()
            .find(|lang| lang.code().eq_ignore_ascii_case(code.trim()))
    }

    /// The next language in `ALL`, wrapping around.
    pub fn next(self) -> Lang {
        Lang::ALL[(self as usize + 1) % Lang::ALL.len()]
    }

    /// The previous language in `ALL`, wrapping around.
    pub fn prev(self) -> Lang {
        Lang::ALL[(self as usize + Lang::ALL.len() - 1) % Lang::ALL.len()]
    }
}

#[inline]
fn pick(texts: [&'static str; 3]) -> &'static str {
    texts[lang() as usize]
}

macro_rules! table {
    ($( $(#[$doc:meta])* pub $name:ident = ko $ko:literal, en $en:literal, ja $ja:literal; )*) => {
        $(
            $(#[$doc])*
            pub fn $name() -> &'static str {
                pick([$ko, $en, $ja])
            }
        )*

        /// Every entry in every language, for the coverage tests.
        #[cfg(test)]
        pub(crate) const ALL: &[(&str, [&str; 3])] = &[$((stringify!($name), [$ko, $en, $ja])),*];
    };
}

table! {
    // ---- Shared -------------------------------------------------------
    /// Wordmark on the top bar and the boot screen.
    pub WORDMARK =
        ko "BEETLE",
        en "BEETLE",
        ja "BEETLE";
    /// Window title.
    pub WINDOW_TITLE =
        ko "Beetle - BMS 리듬 엔진",
        en "Beetle - BMS Rhythm Game",
        ja "Beetle - BMS リズムゲーム";
    /// Caption of the error dialog.
    pub APP_NAME =
        ko "Beetle",
        en "Beetle",
        ja "Beetle";
    /// Error dialog when Direct3D 11 cannot start; `{}` is the error.
    pub FATAL_D3D11 =
        ko "Beetle이 Direct3D 11(하드웨어 또는 WARP)을 시작하지 못했어요.\n\n{}",
        en "Beetle could not start Direct3D 11 (hardware or WARP).\n\n{}",
        ja "Beetle は Direct3D 11（ハードウェアまたは WARP）を起動できませんでした。\n\n{}";
    pub CANCEL =
        ko "취소",
        en "Cancel",
        ja "キャンセル";
    pub BACK =
        ko "뒤로",
        en "Back",
        ja "戻る";
    pub LOADING =
        ko "불러오는 중",
        en "Loading",
        ja "読み込み中";

    // ---- Toasts (short notices over the menus) ------------------------
    /// `{}` is the number of songs read.
    pub TOAST_RESCAN_DONE =
        ko "곡 {}개를 읽었어요",
        en "Songs found: {}",
        ja "{}曲を読み込みました";
    /// `{}` is the file name of the saved screenshot.
    pub TOAST_SCREENSHOT_SAVED =
        ko "스크린샷을 저장했어요: {}",
        en "Screenshot saved: {}",
        ja "スクリーンショットを保存しました: {}";
    /// `{}` is the error.
    pub TOAST_SCREENSHOT_FAILED =
        ko "스크린샷을 저장하지 못했어요: {}",
        en "Could not save the screenshot: {}",
        ja "スクリーンショットを保存できませんでした: {}";
    /// Shown when leaving Settings with a value that only applies after a restart.
    pub TOAST_RESTART_NEEDED =
        ko "재시작 후 적용돼요",
        en "Takes effect after restart",
        ja "再起動後に反映されます";
    pub TOAST_UNSUPPORTED_FILE =
        ko "넣을 수 없는 파일이에요 (폴더, .zip, .rar, .7z, .bmsp, .bms)",
        en "This file cannot be added (folder, .zip, .rar, .7z, .bmsp, .bms)",
        ja "追加できないファイルです（フォルダ、.zip、.rar、.7z、.bmsp、.bms）";
    /// `{}` is the file name of the package.
    pub TOAST_UNINSTALLED_ONE =
        ko "설치되지 않은 패키지: {} / bpm install로 설치하세요",
        en "Package not installed: {} / install with bpm install",
        ja "未インストールのパッケージ: {} / bpm install でインストールしてください";
    /// The first `{}` is the count, the second the first file name.
    pub TOAST_UNINSTALLED_MANY =
        ko "설치되지 않은 패키지 {}개 ({} 외) / bpm install로 설치하세요",
        en "{} packages not installed ({} and others) / install with bpm install",
        ja "未インストールのパッケージ {}件（{} ほか） / bpm install でインストールしてください";
    /// `{}` is the plugin's file name (`beetle_disc.dll`).
    pub TOAST_STALE_PLUGIN =
        ko "{} 플러그인이 오래됐어요 (편곡 코드가 달라요) / 다시 빌드하세요",
        en "{} plugin is out of date (other arranging code) / rebuild it",
        ja "{} プラグインが古いです（編曲コードが違います） / ビルドし直してください";
    /// `{}` is the file name.
    pub TOAST_OPEN_FAILED =
        ko "곡을 열지 못했어요: {}",
        en "Could not open the song: {}",
        ja "曲を開けませんでした: {}";
    /// `{}` is the chart file name. Shown when a chart cannot be read or parsed; nothing plays.
    pub TOAST_CHART_LOAD_FAILED =
        ko "채보를 불러오지 못했어요: {}",
        en "Could not load the chart: {}",
        ja "譜面を読み込めませんでした: {}";
    /// `{}` is the layout name (key mode and preset, e.g. "7K HomeRow (...)").
    pub TOAST_PRESET =
        ko "키 배치: {} 프리셋",
        en "Key layout: {} preset",
        ja "キー配置: {} プリセット";
    /// `{}` is the layout name (key mode and preset).
    pub TOAST_LAYOUT_RESET =
        ko "키 배치를 {} 프리셋으로 되돌렸어요",
        en "Key layout reset to the {} preset",
        ja "キー配置を {} プリセットに戻しました";

    // ---- Title (the first screen after the library is read) -----------
    /// Under the wordmark; `{}` is the app version.
    pub TITLE_TAGLINE =
        ko "BMS Player  v{}",
        en "BMS Player  v{}",
        ja "BMS Player  v{}";
    /// `{}` is the number of songs in the library.
    pub TITLE_SONGS =
        ko "곡 {}개",
        en "Songs: {}",
        ja "{}曲";
    /// The label after the prompt's keycap.
    pub TITLE_START =
        ko "시작",
        en "Start",
        ja "スタート";
    /// Title menu: song select with every song (the free play style).
    pub TITLE_FREE_PLAY =
        ko "프리 플레이",
        en "Free Play",
        ja "フリープレイ";
    /// Title menu: song select with only courses (dan courses among them).
    pub TITLE_COURSE =
        ko "코스",
        en "Course",
        ja "コース";
    /// Song select source tab: songs from folders and packages.
    pub SOURCE_LIBRARY =
        ko "서재",
        en "Library",
        ja "ライブラリ";
    /// Song select source tab: songs from console game discs.
    pub SOURCE_DISC =
        ko "CS 디스크",
        en "CS Disc",
        ja "CSディスク";
    /// The prompt before its keycap: PRESS [ENTER] 시작.
    pub TITLE_PRESS =
        ko "PRESS",
        en "PRESS",
        ja "PRESS";
    /// The keycap of the prompt (the key's own name).
    pub TITLE_ENTER =
        ko "ENTER",
        en "ENTER",
        ja "ENTER";

    // ---- Boot ---------------------------------------------------------
    pub BOOT_TITLE_STARTUP =
        ko "시작하는 중",
        en "Starting up",
        ja "起動しています";
    pub BOOT_TITLE_RESCAN =
        ko "서재를 다시 읽는 중",
        en "Rescanning library",
        ja "ライブラリを再読み込みしています";
    pub BOOT_STATUS_STARTUP =
        ko "곡 목록을 읽는 중",
        en "Reading the song list",
        ja "曲リストを読み込んでいます";
    pub BOOT_STATUS_RESCAN =
        ko "곡 폴더를 검색하는 중",
        en "Scanning song folders",
        ja "曲フォルダを検索しています";

    // ---- Song select --------------------------------------------------
    pub FOLDER =
        ko "폴더",
        en "Folder",
        ja "フォルダ";
    pub SORT =
        ko "정렬",
        en "Sort",
        ja "並べ替え";
    pub OPTIONS =
        ko "옵션",
        en "Options",
        ja "オプション";
    /// Top bar button for the Settings screen (F4).
    pub SETTINGS =
        ko "설정",
        en "Settings",
        ja "設定";
    pub SEARCH_PLACEHOLDER =
        ko "제목, 아티스트 검색",
        en "Search title or artist",
        ja "タイトル、アーティストで検索";
    pub PREVIEW =
        ko "미리듣기",
        en "Preview",
        ja "試聴";
    /// Row tag for a chart with no score yet.
    pub NO_PLAY =
        ko "기록 없음",
        en "No record",
        ja "記録なし";
    pub EMPTY_FOLDER =
        ko "이 폴더에 곡이 없어요.",
        en "No songs in this folder.",
        ja "このフォルダに曲がありません。";
    pub EMPTY_HINT =
        ko "곡 파일(.bms, .bme, .bmsp)을 songs 폴더에 넣고 F5를 눌러 다시 읽으세요.",
        en "Put song files (.bms, .bme, .bmsp) in the songs folder and press F5 to reload.",
        ja "曲ファイル（.bms, .bme, .bmsp）を songs フォルダに入れ、F5 で再読み込みしてください。";
    /// `{}` is the search text.
    pub NO_MATCH =
        ko "\"{}\"에 맞는 곡이 없어요.",
        en "No songs match \"{}\".",
        ja "「{}」に一致する曲がありません。";
    pub SEARCH_HINT =
        ko "/ 키로 검색어를 고치고, Esc로 지워요.",
        en "Press / to edit the search, Esc to clear it.",
        ja "検索語を編集、Esc でクリア";
    pub PERSONAL_BEST =
        ko "최고 기록",
        en "Personal best",
        ja "自己ベスト";
    pub NOT_PLAYED =
        ko "아직 플레이하지 않음",
        en "Not played yet",
        ja "未プレイ";
    pub CLEAR_TO_RECORD =
        ko "이 채보를 클리어하면 기록이 남아요.",
        en "Clear this chart to save a record.",
        ja "この譜面をクリアすると記録が残ります。";
    /// `{}` is the gauge name (GROOVE, HARD, ...).
    pub GAUGE_NAME =
        ko "{} 게이지",
        en "{} gauge",
        ja "{}ゲージ";
    /// `{}` is the play count.
    pub PLAY_COUNT =
        ko "{}회 플레이",
        en "Plays: {}",
        ja "{}回プレイ";
    pub ACCURACY =
        ko "정확도",
        en "Score Rate",
        ja "スコアレート";
    pub MAX_COMBO =
        ko "최대 콤보",
        en "Max Combo",
        ja "最大コンボ";
    pub MIN_BP =
        ko "MIN BP",
        en "MIN BP",
        ja "MIN BP";
    pub PLAY =
        ko "플레이",
        en "Play",
        ja "プレイ";
    pub REPLAY =
        ko "리플레이",
        en "Replay",
        ja "リプレイ";
    pub REPLAY_ARRANGE_CHANGED =
        ko "편곡 규칙이 바뀌어 이 리플레이를 재생할 수 없습니다",
        en "The arrangement rules changed: this replay cannot play",
        ja "編曲のルールが変わったため、このリプレイは再生できません";
    pub AUTO_PLAY =
        ko "자동 플레이",
        en "Auto Play",
        ja "オートプレイ";
    /// Shown after the folder's song count: `{}` is the count.
    pub SONGS_TOTAL =
        ko " / {} 곡",
        en " / {} songs",
        ja " / {}曲";
    pub BPM =
        ko "BPM",
        en "BPM",
        ja "BPM";
    pub NOTES =
        ko "노트",
        en "Notes",
        ja "ノーツ";
    pub MODE =
        ko "모드",
        en "Mode",
        ja "モード";

    // Footer key captions (keycaps keep their English key names).
    pub FOOTER_MOVE =
        ko "이동",
        en "Move",
        ja "移動";
    pub FOOTER_PLAY =
        ko "플레이",
        en "Play",
        ja "プレイ";
    pub FOOTER_HELP =
        ko "도움말",
        en "Help",
        ja "ヘルプ";

    // Folder tree (song select). Mode tags (7+1K) and lamp names (PERFECT) stay in English.
    /// The root of the breadcrumb, above the top-level folders.
    pub FOLDER_ROOT =
        ko "전체",
        en "Top",
        ja "最上位";
    pub FOLDER_ALL =
        ko "전체 곡",
        en "All Songs",
        ja "全曲";
    pub FOLDER_DIRS =
        ko "폴더별",
        en "By Folder",
        ja "フォルダ別";
    pub FOLDER_DISC =
        ko "디스크",
        en "Discs",
        ja "ディスク";
    pub FOLDER_PACKAGES =
        ko "설치한 곡",
        en "Installed Songs",
        ja "インストールした曲";
    pub FOLDER_MODE =
        ko "키 모드",
        en "Key Mode",
        ja "キーモード";
    pub FOLDER_LEVEL =
        ko "레벨",
        en "Level",
        ja "レベル";
    pub FOLDER_LAMP =
        ko "클리어 램프",
        en "Clear Lamp",
        ja "クリアランプ";
    pub FOLDER_TABLE =
        ko "난이도표",
        en "Difficulty Table",
        ja "難易度表";
    /// The first folder of 난이도표: every song in any table.
    pub FOLDER_TABLE_ALL =
        ko "전곡",
        en "All Songs",
        ja "全曲";
    /// The folder of a table's courses (dan certification and others).
    pub FOLDER_COURSES =
        ko "코스",
        en "Courses",
        ja "コース";
    /// The course-only table of a game disc's dan and EXPERT courses: `{}`
    /// is the game.
    pub DISC_COURSE_TABLE =
        ko "{} 코스",
        en "{} Courses",
        ja "{} コース";
    /// Tag on a dan certification course.
    pub COURSE_DAN =
        ko "단위인정",
        en "Dan Certification",
        ja "段位認定";
    /// Tag on any other course.
    pub COURSE_PLAIN =
        ko "코스",
        en "Course",
        ja "コース";
    /// Course detail: a chart of the course the library does not have.
    pub COURSE_CHART_MISSING =
        ko "(없는 곡)",
        en "(not in library)",
        ja "(未所持)";
    /// Course detail and toast: the course cannot start.
    pub COURSE_CANNOT_START =
        ko "없는 곡이 있어 시작할 수 없어요.",
        en "Some songs are not in the library, so it cannot start.",
        ja "未所持の曲があるため開始できません。";
    /// Course detail: rules this version does not apply. `{}` is their names.
    pub COURSE_UNSUPPORTED =
        ko "지원하지 않는 규칙: {}",
        en "Unsupported rules: {}",
        ja "未対応のルール: {}";
    /// Play option value a course decides: `{}` is the value it plays with.
    pub VALUE_COURSE_RULE =
        ko "{} (코스 규칙)",
        en "{} (course rule)",
        ja "{} (コースルール)";
    /// Course detail: the best record. `{}` are the verdict and the EX score.
    pub COURSE_BEST =
        ko "최고 기록: {}, EX {}",
        en "Best: {}, EX {}",
        ja "最高記録: {}, EX {}";
    /// Course result: the run is not saved because of a rule this version lacks.
    pub COURSE_NOT_SAVED_RULES =
        ko "미지원 규칙이 있어 기록하지 않아요",
        en "Not saved: unsupported rules",
        ja "未対応のルールがあるため記録しません";
    /// Course result: the course was passed / failed.
    pub COURSE_PASSED =
        ko "합격",
        en "PASSED",
        ja "合格";
    pub COURSE_FAILED =
        ko "불합격",
        en "FAILED",
        ja "不合格";
    /// Course result: the row adding the songs up.
    pub COURSE_TOTAL =
        ko "합계",
        en "Total",
        ja "合計";
    /// Course result: a song the course never reached.
    pub COURSE_NOT_PLAYED =
        ko "미플레이",
        en "Not played",
        ja "未プレイ";
    /// Course result footer.
    pub COURSE_RESULT_HINT =
        ko "ENTER로 선곡 화면으로 돌아가요.",
        en "Press ENTER to return to song select.",
        ja "ENTER で選曲画面に戻ります。";
    /// Detail panel and footer count of a folder: `{}` is the song count.
    pub FOLDER_SONGS =
        ko "{} 곡",
        en "Songs: {}",
        ja "{}曲";
    /// Footer count while the list is folders only: `{}` is the folder count.
    pub FOLDER_COUNT =
        ko "{} 폴더",
        en "Folders: {}",
        ja "{}フォルダ";
    pub FOLDER_OPEN_HINT =
        ko "ENTER로 열고, BKSP로 위 폴더로 나가요.",
        en "Press ENTER to open, BKSP to go up a folder.",
        ja "ENTER で開き、BKSP で上のフォルダに戻ります。";
    pub FOOTER_OPEN =
        ko "열기",
        en "Open",
        ja "開く";

    // Sort names.
    pub SORT_TITLE =
        ko "제목",
        en "Title",
        ja "タイトル";
    pub SORT_LEVEL =
        ko "레벨",
        en "Level",
        ja "レベル";
    pub SORT_CLEAR_LAMP =
        ko "클리어",
        en "Clear Lamp",
        ja "クリアランプ";
    pub SORT_SCORE_RATE =
        ko "정확도",
        en "Score Rate",
        ja "スコアレート";
    pub SORT_BPM =
        ko "BPM",
        en "BPM",
        ja "BPM";

    // Filter row and result count (song select, F10 focuses the row).
    pub FILTER =
        ko "필터",
        en "Filter",
        ja "フィルター";
    pub FILTER_LEVEL =
        ko "레벨",
        en "Level",
        ja "レベル";
    /// The level bounds while they are not set.
    pub FILTER_LEVEL_MIN_ANY =
        ko "최소",
        en "Min",
        ja "最小";
    pub FILTER_LEVEL_MAX_ANY =
        ko "최대",
        en "Max",
        ja "最大";
    pub FILTER_MISSING =
        ko "없는 곡 포함",
        en "Include missing",
        ja "未所持も表示";
    pub MISSING_TAG =
        ko "없음",
        en "Missing",
        ja "未所持";
    pub NEEDS_BODY_TAG =
        ko "본체 필요",
        en "Needs body",
        ja "本体が必要";
    pub NEEDS_BODY_DETAIL =
        ko "본체 필요 (키음 {}개 없음)",
        en "Needs its body ({} key sounds missing)",
        ja "本体が必要 (キー音{}個なし)";
    pub MISSING_HINT =
        ko "난이도표에 있지만 가지고 있지 않은 곡이에요.",
        en "In the difficulty table, but not in your library.",
        ja "難易度表にありますが、まだ持っていない曲です。";
    pub FOOTER_FETCH =
        ko "받기",
        en "Get",
        ja "入手";
    pub FETCH_ASK =
        ko "'{}'을(를) 받을까요?",
        en "Get '{}'?",
        ja "「{}」を入手しますか？";
    pub FETCH_NONE =
        ko "받을 수 있는 곳을 찾지 못했어요. 본체 페이지에서 직접 받아 주세요.",
        en "Found nowhere to get it from. Get it from the body page.",
        ja "入手先が見つかりません。本体のページから入手してください。";
    pub FETCH_FROM_GINGER =
        ko "곡 전체 (Ginger Rush): {}",
        en "Whole song (Ginger Rush): {}",
        ja "曲全体 (Ginger Rush): {}";
    pub FETCH_FROM_DIFF =
        ko "채보 (차분): {}",
        en "Chart (difference): {}",
        ja "譜面 (差分): {}";
    pub FETCH_FROM_BODY =
        ko "곡 파일 (본체): {}",
        en "Song files (body): {}",
        ja "曲ファイル (本体): {}";
    pub FETCH_DIFF_FIRST =
        ko "같은 제목의 곡이 있어서 차분부터 받아요",
        en "You have a song with this title, so the difference comes first",
        ja "同じ曲名の曲があるので、差分から入手します";
    pub FETCH_ROW_FINDING =
        ko "찾는 중",
        en "Looking",
        ja "検索中";
    pub FETCH_ROW_GETTING =
        ko "받는 중",
        en "Getting",
        ja "入手中";
    pub FETCH_ROW_INSTALLING =
        ko "설치 중",
        en "Installing",
        ja "インストール中";
    pub FETCH_ROW_CANCELLING =
        ko "취소 중",
        en "Cancelling",
        ja "キャンセル中";
    pub FETCH_AS_PACKAGE =
        ko "패키지로 설치해요. 이미 있는 곡의 차분은 그 곡의 키음으로 플레이해요",
        en "Installed as a package. A difference of a song you have plays with its key sounds",
        ja "パッケージとしてインストールします。持っている曲の差分はその曲のキー音で遊べます";
    pub FETCH_GO =
        ko "받기",
        en "Get",
        ja "入手";
    pub FETCH_OPEN_BODY =
        ko "본체 페이지 열기",
        en "Open the body page",
        ja "本体のページを開く";
    pub FETCH_DONE =
        ko "'{}'을(를) 받았어요",
        en "Got '{}'",
        ja "「{}」を入手しました";
    pub FETCH_DONE_NEEDS_BODY =
        ko "'{}'을(를) 받았어요. 키음 {}개가 없어 본체가 필요해요",
        en "Got '{}'. {} key sounds are missing: it needs its body",
        ja "「{}」を入手しました。キー音が{}個なく、本体が必要です";
    pub FETCH_NO_MATCH =
        ko "받은 파일에 이 곡의 채보가 없어 저장하지 않았어요",
        en "The download did not have this chart, so nothing was kept",
        ja "入手したファイルにこの譜面がなく、保存しませんでした";
    pub FETCH_FAILED =
        ko "받지 못했어요. 네트워크를 확인해 주세요",
        en "Could not get it. Check the network",
        ja "入手できませんでした。ネットワークを確認してください";
    pub FETCH_CANCELLED =
        ko "받기를 취소했어요",
        en "Cancelled",
        ja "入手を中止しました";
    pub FILTER_UNPLAYED =
        ko "미플레이만",
        en "Unplayed only",
        ja "未プレイのみ";
    pub FILTER_UNCLEARED =
        ko "미클리어만",
        en "Uncleared only",
        ja "未クリアのみ";
    pub FILTER_RESET =
        ko "초기화",
        en "Reset",
        ja "リセット";
    /// Empty list while a filter is on and there is no search.
    pub FILTER_NO_MATCH =
        ko "필터에 맞는 곡이 없어요.",
        en "No songs match the filter.",
        ja "フィルターに一致する曲がありません。";
    pub FILTER_EMPTY_HINT =
        ko "필터를 바꾸거나 초기화하세요.",
        en "Change or reset the filter.",
        ja "フィルターを変更するかリセットしてください。";
    /// `{}` is the number of songs found.
    pub RESULT_COUNT =
        ko "{}곡 찾음",
        en "Matches: {}",
        ja "{}曲見つかりました";

    // Help overlay (song select, ? key). Keys stay English keycaps.
    pub HELP_TITLE =
        ko "도움말",
        en "Help",
        ja "ヘルプ";
    pub HELP_CLOSE =
        ko "? 또는 ESC로 닫아요",
        en "Press ? or ESC to close",
        ja "? または ESC で閉じます";
    pub HELP_GROUP_MOVE =
        ko "이동",
        en "Move",
        ja "移動";
    pub HELP_GROUP_FOLDER =
        ko "폴더",
        en "Folders",
        ja "フォルダ";
    pub HELP_GROUP_SONG =
        ko "곡",
        en "Songs",
        ja "曲";
    pub HELP_GROUP_OPTIONS =
        ko "옵션과 설정",
        en "Options and Settings",
        ja "オプションと設定";
    pub HELP_GROUP_FILTER =
        ko "필터와 정렬",
        en "Filter and Sort",
        ja "フィルターと並べ替え";
    pub HELP_GROUP_MISC =
        ko "기타",
        en "Other",
        ja "その他";
    pub HELP_CAP_MOUSE =
        ko "마우스",
        en "Mouse",
        ja "マウス";
    pub HELP_CAP_DROP =
        ko "끌어다 놓기",
        en "Drag and drop",
        ja "ドラッグ&ドロップ";
    pub HELP_MOVE_ONE =
        ko "한 줄씩 움직여요",
        en "Move one row at a time",
        ja "1行ずつ移動します";
    pub HELP_MOVE_PAGE =
        ko "10줄씩 움직여요",
        en "Move ten rows at a time",
        ja "10行ずつ移動します";
    pub HELP_MOVE_ENDS =
        ko "처음과 끝으로 가요",
        en "Jump to the first or last row",
        ja "先頭と末尾に移動します";
    pub HELP_MOUSE_WHEEL =
        ko "휠로 목록을 굴려요",
        en "Scroll the list with the wheel",
        ja "ホイールで一覧をスクロールします";
    pub HELP_MOUSE_ROW =
        ko "줄을 누르면 골라요",
        en "Click a row to pick it",
        ja "行をクリックして選びます";
    pub HELP_FOLDER_UP =
        ko "한 단계 위 폴더로 가요",
        en "Go up one folder level",
        ja "一つ上のフォルダに戻ります";
    pub HELP_FOLDER_OPEN =
        ko "폴더는 열고 곡은 재생해요",
        en "Open a folder, or play a song",
        ja "フォルダは開き、曲はプレイします";
    pub HELP_FOLDER_SIDE =
        ko "같은 단계의 이전과 다음 폴더",
        en "Previous and next folder at the same level",
        ja "同じ階層の前後のフォルダ";
    pub HELP_MOUSE_SIDE =
        ko "상단 < > 버튼으로 옆 폴더",
        en "Top < > buttons: adjacent folder",
        ja "上部の < > ボタンで隣のフォルダ";
    pub HELP_MOUSE_CRUMB =
        ko "빵부스러기를 누르면 그 폴더",
        en "Click a breadcrumb to go to that folder",
        ja "パンくずをクリックするとそのフォルダに移動します";
    pub HELP_SONG_PLAY =
        ko "선택한 곡을 플레이해요",
        en "Play the selected song",
        ja "選んだ曲をプレイします";
    pub HELP_SONG_AUTO =
        ko "자동 플레이를 켜고 꺼요",
        en "Turn Auto Play on or off",
        ja "オートプレイのオン・オフを切り替えます";
    pub HELP_SONG_REPLAY =
        ko "저장된 리플레이를 재생해요",
        en "Play a saved replay",
        ja "保存されたリプレイを再生します";
    pub HELP_SONG_CHART =
        ko "묶음 행의 채보를 바꿔요",
        en "Change the chart of a grouped row",
        ja "グループ行の譜面を切り替えます";
    pub HELP_MOUSE_AGAIN =
        ko "고른 줄을 다시 누르면 재생",
        en "Click the selected row again to play",
        ja "選んだ行をもう一度クリックするとプレイします";
    pub HELP_OPTIONS =
        ko "플레이 옵션을 열어요",
        en "Open play options",
        ja "プレイオプションを開きます";
    pub HELP_SETTINGS =
        ko "설정 화면을 열어요",
        en "Open the Settings screen",
        ja "設定画面を開きます";
    pub HELP_KEYS =
        ko "키 설정을 열어요",
        en "Open Key Config",
        ja "キー設定を開きます";
    pub HELP_MOUSE_BUTTONS =
        ko "상단의 옵션, 설정 버튼",
        en "Options and Settings buttons at the top",
        ja "上部のオプション、設定ボタン";
    pub HELP_SEARCH =
        ko "검색창을 열어요",
        en "Open search",
        ja "検索欄を開きます";
    pub HELP_SORT =
        ko "정렬 기준을 바꿔요",
        en "Change the sort order",
        ja "並べ替えの基準を変更します";
    pub HELP_FILTER =
        ko "필터 줄에 초점을 줘요",
        en "Move focus to the filter row",
        ja "フィルター行にフォーカスを移します";
    pub HELP_MOUSE_FILTER =
        ko "정렬, 필터 칩, 검색창 누르기",
        en "Click sort, filter chips, or the search box",
        ja "並べ替え、フィルターチップ、検索欄をクリック";
    pub HELP_BACK_QUIT =
        ko "한 단계 위, 루트에서는 타이틀로",
        en "Go up one level; back to the title at the top level",
        ja "一つ上の階層へ。最上位ではタイトルへ戻ります";
    pub HELP_SOURCE =
        ko "서재와 CS 디스크를 바꿔요",
        en "Switch between the library and CS discs",
        ja "ライブラリと CS ディスクを切り替えます";
    pub HELP_RESCAN =
        ko "곡 목록을 다시 읽어요",
        en "Rescan the song list",
        ja "曲リストを再読み込みします";
    pub HELP_HELP =
        ko "도움말을 열고 닫아요",
        en "Open or close help",
        ja "ヘルプを開閉します";
    pub HELP_DROP =
        ko "파일이나 폴더를 끌어다 놓으면 곡을 넣어요",
        en "Drop files or folders here to add songs",
        ja "ファイルやフォルダをドロップすると曲を追加します";
    pub HELP_SONG_MENU =
        ko "곡 메뉴: 폴더 열기, 삭제, 버전 고르기 (우클릭도 돼요)",
        en "Song menu: open folder, delete, choose version (or right-click)",
        ja "曲メニュー: フォルダを開く、削除、バージョン選択（右クリックでも可）";

    // First run: the library has no songs. The guide lists two ways to add songs.
    pub GUIDE_TITLE =
        ko "아직 곡이 없어요",
        en "No songs yet",
        ja "まだ曲がありません";
    pub GUIDE_LEAD =
        ko "곡을 넣는 방법은 두 가지예요.",
        en "There are two ways to add songs.",
        ja "曲を追加する方法は2つあります。";
    pub GUIDE_LINK =
        ko "이미 가진 BMS 폴더를 연결해요. 복사하지 않고 그 자리에서 읽어요.",
        en "Link a BMS folder you already have. It is read where it is, not copied.",
        ja "お持ちの BMS フォルダを追加します。コピーせずその場所から読み込みます。";
    pub GUIDE_DROP =
        ko "곡 파일(압축 파일, .bmsp)이나 폴더를 창에 끌어다 놓아요.",
        en "Drag song files (archives, .bmsp) or folders into this window.",
        ja "曲ファイル（圧縮ファイル、.bmsp）やフォルダをウィンドウにドラッグ&ドロップします。";
    pub GUIDE_BTN_LINK =
        ko "기존 BMS 폴더 연결",
        en "Link a BMS Folder",
        ja "BMS フォルダを追加";
    /// Title of the folder picker (the guide's button, the Song Folders list).
    pub FOLDER_PICK_TITLE =
        ko "연결할 BMS 폴더 고르기",
        en "Choose a BMS folder to link",
        ja "追加する BMS フォルダを選択";

    // The Song Folders list (Settings): the folders linked in library.dat.
    pub FOLDERS_TITLE =
        ko "곡 폴더",
        en "Song Folders",
        ja "曲フォルダ";
    pub FOLDERS_NOTE =
        ko "연결한 폴더는 그 자리에서 읽어요. 연결을 끊어도 파일은 지워지지 않아요.",
        en "Linked folders are read where they are. Unlinking one deletes no files.",
        ja "追加したフォルダはその場所から読み込みます。解除してもファイルは削除されません。";
    pub FOLDERS_EMPTY =
        ko "연결한 폴더가 없어요",
        en "No folders linked",
        ja "追加したフォルダはありません";
    pub FOLDERS_ADD =
        ko "폴더 추가",
        en "Add Folder",
        ja "フォルダを追加";
    pub FOLDERS_UNLINK =
        ko "연결 끊기",
        en "Unlink",
        ja "解除";
    pub FOLDERS_KEYS =
        ko "DEL 연결 끊기 / ESC 닫기",
        en "DEL unlink / ESC close",
        ja "DEL 解除 / ESC 閉じる";
    /// `{}` is the folder.
    pub TOAST_UNLINKED =
        ko "폴더 연결을 끊었어요: {}",
        en "Folder unlinked: {}",
        ja "フォルダを解除しました: {}";
    pub TOAST_LIBRARY_SAVE_FAILED =
        ko "폴더 목록(library.dat)을 저장하지 못했어요",
        en "Could not save the folder list (library.dat)",
        ja "フォルダ一覧（library.dat）を保存できませんでした";

    // Drag overlay: a file is dragged over the window (song select).
    pub DROP_TITLE =
        ko "여기에 놓으면 곡을 넣어요",
        en "Drop here to add songs",
        ja "ここにドロップして曲を追加";
    pub DROP_NOTE =
        ko "압축 파일과 .bmsp는 설치하고, 폴더는 그 자리에서 연결해요. .bms 채보는 바로 열어요.",
        en "Archives and .bmsp files are installed, folders are linked where they are. A .bms chart opens at once.",
        ja "圧縮ファイルと .bmsp はインストールし、フォルダはその場所のまま追加します。.bms 譜面はすぐに開きます。";

    // Adding dropped songs (song select and the other menus show the toasts).
    /// `{}`: the item being added (1-based), the items dropped, the file or folder name.
    pub INSTALL_PROGRESS =
        ko "곡 넣는 중 ({}/{}) {} - 누르면 취소",
        en "Adding songs ({}/{}) {} - click to cancel",
        ja "曲を追加中（{}/{}）{} - クリックで中止";
    pub INSTALL_CANCELLING =
        ko "곡 넣기를 멈추는 중...",
        en "Stopping...",
        ja "中止しています...";
    /// `{}` is the song name.
    pub INSTALL_ADDED_ONE =
        ko "곡을 넣었어요: {}",
        en "Song added: {}",
        ja "曲を追加しました: {}";
    /// `{}` is the folder.
    pub INSTALL_LINKED_ONE =
        ko "폴더를 연결했어요: {}",
        en "Folder linked: {}",
        ja "フォルダを追加しました: {}";
    /// Parts of the summary of several, joined with ", ". `{}` is a count.
    pub INSTALL_ADDED_MANY =
        ko "{}곡 추가",
        en "{} songs added",
        ja "{}曲追加";
    pub INSTALL_LINKED_MANY =
        ko "폴더 {}개 연결",
        en "{} folders linked",
        ja "フォルダ{}件追加";
    pub INSTALL_SKIPPED_MANY =
        ko "{}개 건너뜀",
        en "{} skipped",
        ja "{}件スキップ";
    /// Ends a summary with songs left out: the toast opens their list.
    pub INSTALL_SEE_WHY =
        ko " - 누르면 이유 보기",
        en " - click for details",
        ja " - クリックで詳細";
    /// `{}`: the file or folder name, then why.
    pub INSTALL_FAILED_ONE =
        ko "넣지 못했어요: {} ({})",
        en "Not added: {} ({})",
        ja "追加できませんでした: {}（{}）";
    pub INSTALL_CANCELLED =
        ko "곡 넣기를 멈췄어요",
        en "Stopped adding songs",
        ja "曲の追加を中止しました";
    pub INSTALL_NOTHING =
        ko "넣은 곡이 없어요",
        en "No songs were added",
        ja "追加された曲はありません";
    // Why a song was left out.
    pub SKIP_NO_CHARTS =
        ko "BMS 채보 파일이 없어요",
        en "no BMS chart files in it",
        ja "BMS 譜面ファイルがありません";
    pub SKIP_UNPACK =
        ko "압축을 풀지 못했어요",
        en "could not be unpacked",
        ja "展開できませんでした";
    pub SKIP_DECLINED =
        ko "넣지 않기로 했어요",
        en "left out by choice",
        ja "入れないことにしました";
    /// `{}` is the song's title.
    pub ASK_ALREADY_THERE =
        ko "'{}' 곡은 이미 있어요",
        en "'{}' is already in the library",
        ja "「{}」はすでにあります";
    /// `{}` is the song's title.
    pub ASK_OTHER_SET =
        ko "'{}' 곡의 다른 키음이에요",
        en "Another key sound set for '{}'",
        ja "「{}」の別のキー音です";
    /// `{}` is what is being added (file or folder name).
    pub ASK_ITEM =
        ko "추가하려는 것: {}",
        en "Adding: {}",
        ja "追加するもの: {}";
    /// `{}`: format and quality, file count, size, where.
    pub ASK_HAVE =
        ko "있는 것  {}",
        en "Have  {}",
        ja "既存  {}";
    pub ASK_NEW =
        ko "새 것  {}",
        en "New  {}",
        ja "新規  {}";
    /// `{}` files, `{}` MB.
    pub ASK_FILES =
        ko "{}개, {} MB",
        en "{} files, {} MB",
        ja "{}個、{} MB";
    pub ASK_BETTER =
        ko "음질 더 좋음",
        en "clearly better",
        ja "高音質";
    pub ASK_SKIP =
        ko "건너뛰기",
        en "Skip",
        ja "スキップ";
    pub ASK_ADD_ANYWAY =
        ko "그래도 넣기",
        en "Add anyway",
        ja "それでも入れる";
    pub ASK_ADD_BOTH =
        ko "따로 넣기 (둘 다 둠)",
        en "Add alongside (keep both)",
        ja "別に入れる（両方残す）";
    pub ASK_REPLACE =
        ko "바꾸기 (있는 패키지 지움)",
        en "Replace (removes the installed package)",
        ja "置き換える（既存パッケージを削除）";
    pub SKIP_ALREADY_INSTALLED =
        ko "이미 있는 곡이에요",
        en "already installed",
        ja "すでにある曲です";
    pub SKIP_ALREADY_LINKED =
        ko "이미 연결된 폴더예요",
        en "already linked",
        ja "すでに追加されたフォルダです";
    pub SKIP_FAILED =
        ko "읽을 수 없어요",
        en "could not be read",
        ja "読み込めませんでした";
    pub SKIP_UNSUPPORTED =
        ko "넣을 수 없는 파일이에요",
        en "not a song file",
        ja "追加できないファイルです";
    pub SKIP_LIBRARY =
        ko "곡 폴더 목록을 저장하지 못했어요",
        en "the folder list could not be saved",
        ja "フォルダ一覧を保存できませんでした";
    pub SKIPPED_TITLE =
        ko "넣지 못한 곡",
        en "Not Added",
        ja "追加できなかった曲";
    pub SKIPPED_CLOSE =
        ko "ESC로 닫아요",
        en "ESC to close",
        ja "ESC で閉じる";
    /// `{}` is how many more rows there are.
    pub SKIPPED_MORE =
        ko "그 밖에 {}개",
        en "{} more",
        ja "ほか{}件";

    // The song menu (song select: right-click a song, or M).
    pub MENU_OPEN_FOLDER =
        ko "폴더 열기",
        en "Open Folder",
        ja "フォルダを開く";
    pub MENU_EDITIONS =
        ko "판 고르기",
        en "Choose Edition",
        ja "版を選ぶ";
    /// `{}` is a package version's label (install date and hash).
    pub MENU_EDITION_VERSION =
        ko "{} - 패키지의 다른 버전",
        en "{} - other package version",
        ja "{} - パッケージの別バージョン";
    pub MENU_CLEANUP =
        ko "겹치거나 음질 낮은 키음 세트 정리",
        en "Clean Up Duplicate or Worse Key Sounds",
        ja "重複・低音質のキー音セットを整理";
    pub MENU_CLEANUP_CONFIRM =
        ko "정리하기",
        en "Clean Up",
        ja "整理する";
    pub MENU_LINK_BODY =
        ko "본체 연결",
        en "Link to Body",
        ja "本体とつなぐ";
    pub MENU_LINK_BODY_NOTE =
        ko "키음을 가져올 본체 곡을 고르세요",
        en "Pick the song whose key sounds this chart uses",
        ja "キー音を借りる本体の曲を選んでください";
    pub MENU_LINK_BODY_NONE =
        ko "같은 제목의 곡이 없어요. 본체를 먼저 넣어 주세요",
        en "No song with this title. Add the body first",
        ja "同じタイトルの曲がありません。先に本体を追加してください";
    /// `{}` is how many folders or packages go.
    pub MENU_CLEANUP_NOTE =
        ko "서재 폴더와 겹치거나 음질이 확실히 낮은 키음 세트 {}곳을 치워요. 폴더는 .bpm-trash로 옮기고 패키지는 지워요. 다른 곳에 없는 채보는 남겨요.",
        en "Removes {} key sound sets that copy a library folder or are clearly worse: folders move to .bpm-trash, packages are deleted. Charts found nowhere else stay.",
        ja "ライブラリのフォルダと重複するか音質が明らかに低いキー音セット{}件を片付けます。フォルダは.bpm-trashへ移し、パッケージは削除します。他にない譜面は残します。";
    pub MENU_DELETE =
        ko "삭제",
        en "Delete",
        ja "削除";
    pub MENU_HIDE =
        ko "목록에서 숨기기",
        en "Hide from List",
        ja "一覧から隠す";
    pub MENU_DELETE_CONFIRM =
        ko "삭제하기",
        en "Delete",
        ja "削除する";
    pub MENU_DELETE_NOTE =
        ko "이 곡을 지울까요? 되돌릴 수 없어요.",
        en "Delete this song? This cannot be undone.",
        ja "この曲を削除しますか？元に戻せません。";
    /// `{}` is how many chart-only packages play with the song's key sounds.
    pub MENU_DELETE_NOTE_LEANING =
        ko "채보만 든 패키지 {}개가 이 키음을 써요. 지우면 그 채보는 소리가 안 나요.",
        en "{} chart-only packages play with these key sounds; their charts go silent.",
        ja "譜面だけのパッケージ{}件がこのキー音を使います。削除すると無音になります。";
    /// `{}` is how many charts go with it.
    pub MENU_DELETE_NOTE_MANY =
        ko "함께 들어온 채보 {}개가 모두 지워져요. 되돌릴 수 없어요.",
        en "All {} charts that came with it are deleted. This cannot be undone.",
        ja "一緒に追加された譜面{}件がすべて削除されます。元に戻せません。";
    /// `{}` is the version label; marks the version that plays.
    /// `{}` is the key sound set's label; marks the set that plays.
    pub MENU_SOUND_SET_ACTIVE =
        ko "{} - 지금 쓰는 세트",
        en "{} - in use",
        ja "{} - 使用中";
    /// `{}` is the key sound set's label; marks a set another is clearly better than.
    pub MENU_SOUND_SET_WORSE =
        ko "{} (음질 낮음)",
        en "{} (worse)",
        ja "{}（低音質）";
    pub MENU_KEYS =
        ko "ENTER 선택 / ESC 닫기",
        en "ENTER select / ESC close",
        ja "ENTER 選択 / ESC 閉じる";
    /// `{}` is the song title.
    pub TOAST_DELETED =
        ko "곡을 지웠어요: {}",
        en "Song deleted: {}",
        ja "曲を削除しました: {}";
    pub TOAST_VERSION_SET =
        ko "버전을 바꿨어요: {}",
        en "Version changed: {}",
        ja "バージョンを変更しました: {}";
    pub TOAST_HIDDEN =
        ko "목록에서 숨겼어요: {}",
        en "Hidden from the list: {}",
        ja "一覧から隠しました: {}";
    pub TOAST_UNHIDDEN =
        ko "숨긴 곡을 모두 다시 보여요",
        en "Hidden songs are shown again",
        ja "隠した曲をすべて再表示します";
    pub TOAST_SONG_CHANGE_FAILED =
        ko "곡을 바꾸지 못했어요. 곡을 재생 중이면 잠시 뒤 다시 해 보세요",
        en "Could not change the song. If it is playing, try again in a moment",
        ja "曲を変更できませんでした。再生中の場合は少し待ってから再試行してください";
    /// `{}` is the key sound set's label.
    pub TOAST_SOUND_SET =
        ko "이제 {} 키음으로 플레이해요",
        en "Now playing with {} key sounds",
        ja "これから{}のキー音でプレイします";
    /// `{}` is the song title.
    pub TOAST_BODY_LINKED =
        ko "{}을(를) 본체와 연결했어요",
        en "Linked {} to its body",
        ja "{}を本体とつなぎました";
    pub TOAST_CLEANED =
        ko "{}의 키음 세트를 정리했어요",
        en "Cleaned up the key sounds of {}",
        ja "{}のキー音セットを整理しました";
    /// `{}` is the set's label, `{}` how many other songs took it too.
    pub TOAST_SOUND_SET_SAME_SOURCE =
        ko "이제 {} 키음으로 플레이해요 (같은 출처 {}곡도)",
        en "Now playing with {} key sounds (and {} songs from the same source)",
        ja "これから{}のキー音でプレイします（同じ出所の{}曲も）";
    pub TOAST_SOUND_SET_SAVE_FAILED =
        ko "키음 세트 선택(songs.dat)을 저장하지 못했어요",
        en "Could not save the key sound choice (songs.dat)",
        ja "キー音セットの選択（songs.dat）を保存できませんでした";
    pub TOAST_HIDDEN_SAVE_FAILED =
        ko "숨긴 곡 목록(hidden.dat)을 저장하지 못했어요",
        en "Could not save the hidden list (hidden.dat)",
        ja "非表示リスト（hidden.dat）を保存できませんでした";
    pub TOAST_FOLDER_FAILED =
        ko "폴더를 열지 못했어요",
        en "Could not open the folder",
        ja "フォルダを開けませんでした";

    // Play options panel (song select, TAB / O): per-play values only.
    pub MODAL_PLAY_OPTIONS =
        ko "플레이 옵션",
        en "Play Options",
        ja "プレイオプション";
    pub GROUP_PLAY =
        ko "플레이",
        en "Play",
        ja "プレイ";
    pub GROUP_SESSION =
        ko "세션",
        en "Session",
        ja "セッション";
    /// Play options for GuitarFreaks & DrumMania disc charts (B29).
    pub GROUP_ARRANGE =
        ko "편곡",
        en "Arrangement",
        ja "アレンジ";
    pub GROUP_DISPLAY =
        ko "화면",
        en "Display",
        ja "画面";
    pub GROUP_AUDIO =
        ko "소리",
        en "Sound",
        ja "サウンド";
    pub GROUP_JUDGE_INPUT =
        ko "판정과 입력",
        en "Judge & Input",
        ja "判定・入力";
    pub GROUP_PLAY_SCREEN =
        ko "플레이 화면",
        en "Play Screen",
        ja "プレイ画面";
    /// Settings footer: TAB moves to the next page.
    pub HINT_PAGE =
        ko "분류",
        en "Category",
        ja "カテゴリ";
    pub ROW_GREEN =
        ko "노트 속도",
        en "Note Speed",
        ja "ノーツ速度";
    pub ROW_SPEED_ANCHOR =
        ko "속도 기준",
        en "Speed Anchor",
        ja "速度基準";
    pub SPEED_ANCHOR_START =
        ko "시작 BPM",
        en "Start BPM",
        ja "開始 BPM";
    pub SPEED_ANCHOR_MIN =
        ko "최저 BPM",
        en "Min BPM",
        ja "最低 BPM";
    pub SPEED_ANCHOR_MAX =
        ko "최고 BPM",
        en "Max BPM",
        ja "最高 BPM";
    pub SPEED_ANCHOR_MAIN =
        ko "주 BPM",
        en "Main BPM",
        ja "メイン BPM";
    pub SPEED_ANCHOR_CONSTANT =
        ko "상수",
        en "Constant",
        ja "コンスタント";
    pub ROW_LANE_COVER =
        ko "레인 커버",
        en "Lane Cover",
        ja "レーンカバー";
    pub ROW_MODIFIER =
        ko "모디파이어",
        en "Modifier",
        ja "配置オプション";
    pub ROW_GAUGE =
        ko "게이지",
        en "Gauge",
        ja "ゲージ";
    pub ROW_LN_MODE =
        ko "LN 모드",
        en "LN Mode",
        ja "LN モード";
    pub ROW_AUTO_PLAY =
        ko "자동 플레이",
        en "Auto Play",
        ja "オートプレイ";
    pub ROW_START_MEASURE =
        ko "시작 마디",
        en "Start Measure",
        ja "開始小節";
    pub ROW_ARRANGE_LANES =
        ko "편곡 키 수",
        en "Arrange To",
        ja "アレンジのキー数";
    pub ROW_ARRANGE_PRESET =
        ko "프리셋",
        en "Preset",
        ja "プリセット";
    pub ROW_ARRANGE_ADVANCED =
        ko "고급 옵션",
        en "Advanced Options",
        ja "詳細オプション";
    pub VALUE_ARRANGE_AUTO =
        ko "자동",
        en "Auto",
        ja "自動";
    pub VALUE_ARRANGE_FLOW =
        ko "흐름",
        en "Flow",
        ja "流れ";
    pub VALUE_ARRANGE_ALT =
        ko "양손 교대",
        en "Alternate",
        ja "両手交互";
    pub VALUE_ARRANGE_EASY =
        ko "쉬움",
        en "Easy",
        ja "やさしい";
    pub VALUE_ARRANGE_SESSION =
        ko "세션",
        en "Session",
        ja "セッション";
    pub VALUE_ARRANGE_SONG =
        ko "곡 구성",
        en "Song",
        ja "曲構成";
    pub VALUE_ARRANGE_NN =
        ko "신경망",
        en "Neural",
        ja "ニューラル";
    pub VALUE_ARRANGE_NNR =
        ko "신경망+규칙",
        en "Neural + rules",
        ja "ニューラル+ルール";
    pub VALUE_ARRANGE_PAT =
        ko "패턴",
        en "Patterns",
        ja "パターン";
    pub VALUE_ARRANGE_CP =
        ko "복사",
        en "Copied",
        ja "コピー";
    pub VALUE_ARRANGE_ORIG =
        ko "원본",
        en "Original",
        ja "原譜";
    pub VALUE_ARRANGE_INT =
        ko "의도",
        en "Intent",
        ja "意図";
    pub VALUE_ARRANGE_CUSTOM =
        ko "직접 설정",
        en "Custom",
        ja "カスタム";
    pub VALUE_FOLDED =
        ko "접힘",
        en "Hidden",
        ja "閉じる";
    pub VALUE_UNFOLDED =
        ko "펼침",
        en "Shown",
        ja "開く";
    pub ROW_ARRANGE_PITCH =
        ko "음 높이 (기타)",
        en "Pitch (Guitar)",
        ja "音の高さ (ギター)";
    pub ROW_ARRANGE_HOME =
        ko "북 자리 (드럼)",
        en "Drum Homes",
        ja "ドラムの定位置";
    pub ROW_ARRANGE_STICK =
        ko "양손 교대 (드럼)",
        en "Sticking (Drums)",
        ja "左右交互 (ドラム)";
    pub ROW_ARRANGE_TRILL =
        ko "트릴",
        en "Trill",
        ja "トリル";
    pub ROW_ARRANGE_BAL =
        ko "레인 균형",
        en "Lane Balance",
        ja "レーンのバランス";
    pub ROW_ARRANGE_HAND =
        ko "양손 나누기",
        en "Split Hands",
        ja "両手に分ける";
    pub ROW_ARRANGE_VARY =
        ko "반복 바꾸기",
        en "Vary Repeats",
        ja "繰り返しを変える";
    pub ROW_ARRANGE_EDGE =
        ko "바깥 레인 (8K)",
        en "Outer Lanes (8K)",
        ja "外側のレーン (8K)";
    pub ROW_ARRANGE_RUN =
        ko "한 손 연속 허용",
        en "One-Hand Run",
        ja "片手で続く数";
    pub ROW_ARRANGE_SPLIT =
        ko "동시치기 양손으로",
        en "Chords on Both Hands",
        ja "同時押しを両手に";
    pub ROW_ARRANGE_JJ =
        ko "2연타 남기기",
        en "Keep Doubles",
        ja "2連打を残す";
    pub ROW_ARRANGE_FIG =
        ko "연타를 도형으로",
        en "Figures for Repeats",
        ja "連打を図形に";
    pub ROW_ARRANGE_MOTIF =
        ko "손 모양 반복",
        en "Repeat Hand Shapes",
        ja "手の形を繰り返す";
    pub ROW_ARRANGE_ACC =
        ko "강세 동시치기",
        en "Accent Chords",
        ja "アクセントの同時押し";
    pub ROW_ARRANGE_EVEN =
        ko "밀도 고르게",
        en "Level Density",
        ja "密度をそろえる";
    pub ROW_ARRANGE_LN =
        ko "롱노트 (기타)",
        en "Long Notes (Guitar)",
        ja "ロングノーツ (ギター)";
    pub ROW_ARRANGE_FLIP =
        ko "킥 뒤집기",
        en "Flip the Kick",
        ja "キックを反対側へ";
    pub ROW_ARRANGE_TRIG =
        ko "바깥 레인에 강세 (8K)",
        en "Accents on Outer Lanes (8K)",
        ja "外側のレーンにアクセント (8K)";
    pub ROW_ARRANGE_THIN =
        ko "노트 솎기",
        en "Thin Notes",
        ja "ノーツの間引き";
    pub ROW_ARRANGE_MIX =
        ko "다른 파트 섞기",
        en "Mix Other Parts",
        ja "他のパートを混ぜる";
    pub ROW_ARRANGE_JACK =
        ko "같은 레인 간격",
        en "Same-Lane Gap",
        ja "同じレーンの間隔";
    pub ROW_ARRANGE_NOISE =
        ko "무작위 양",
        en "Randomness",
        ja "ランダムの量";
    pub ROW_ARRANGE_SEED =
        ko "시드",
        en "Seed",
        ja "シード";
    pub ROW_JUDGE_OFFSET =
        ko "판정 오프셋",
        en "Judge Offset",
        ja "判定オフセット";
    pub ROW_MASTER_VOLUME =
        ko "전체 볼륨",
        en "Master Volume",
        ja "マスター音量";
    pub ROW_BGM_VOLUME =
        ko "배경음 볼륨",
        en "BGM Volume",
        ja "BGM 音量";
    pub ROW_KEY_VOLUME =
        ko "키음 볼륨",
        en "Key Volume",
        ja "キー音の音量";
    pub ROW_SFX_VOLUME =
        ko "효과음 볼륨",
        en "SFX Volume",
        ja "効果音の音量";
    pub ROW_AUDIO_DEVICE =
        ko "출력 장치",
        en "Output Device",
        ja "出力デバイス";
    pub ROW_VISUAL_OFFSET =
        ko "비주얼 오프셋",
        en "Visual Offset",
        ja "表示オフセット";
    pub ROW_JUDGE_POSITION =
        ko "판정 표시 위치",
        en "Judge Position",
        ja "判定表示位置";
    pub JUDGE_POS_UPPER =
        ko "위",
        en "Upper",
        ja "上";
    pub JUDGE_POS_MIDDLE =
        ko "가운데",
        en "Middle",
        ja "中央";
    pub JUDGE_POS_LOWER =
        ko "아래",
        en "Lower",
        ja "下";
    pub ROW_NOTE_SIZE =
        ko "노트 크기",
        en "Note Size",
        ja "ノーツサイズ";
    pub ROW_REDUCE_FLASHES =
        ko "플래시 줄이기",
        en "Reduce Flashes",
        ja "フラッシュを抑える";
    pub ROW_PLAYFIELD =
        ko "플레이필드",
        en "Playfield",
        ja "プレイフィールド";
    pub ROW_SCRATCH =
        ko "스크래치",
        en "Scratch",
        ja "スクラッチ";
    pub ROW_BGA =
        ko "BGA",
        en "BGA",
        ja "BGA";
    pub ROW_TRACK_BGA =
        ko "트랙 BGA",
        en "Track BGA",
        ja "トラック BGA";
    pub ROW_KEY_HINT =
        ko "플레이 중 키 안내",
        en "Key Hints While Playing",
        ja "プレイ中のキーヒント";
    pub KEY_HINT_FIRST =
        ko "처음 3초만",
        en "First 3 seconds",
        ja "最初の3秒だけ";
    pub KEY_HINT_ALWAYS =
        ko "항상",
        en "Always",
        ja "常に";
    pub KEY_HINT_OFF =
        ko "끄기",
        en "Off",
        ja "オフ";
    pub ROW_DISPLAY_MODE =
        ko "화면 모드",
        en "Display Mode",
        ja "画面モード";
    pub ROW_RESOLUTION =
        ko "해상도",
        en "Resolution",
        ja "解像度";
    pub ROW_GRAPHICS =
        ko "그래픽",
        en "Graphics",
        ja "描画方式";
    pub ROW_TARGET_FPS =
        ko "목표 FPS",
        en "Target FPS",
        ja "目標 FPS";
    pub ROW_KEY_LAYOUT =
        ko "키 배치",
        en "Key Layout",
        ja "キー配置";
    pub ROW_TURNTABLE =
        ko "턴테이블 축",
        en "Turntable Axis",
        ja "ターンテーブル軸";
    pub VALUE_ON =
        ko "켜짐",
        en "On",
        ja "オン";
    pub VALUE_OFF =
        ko "꺼짐",
        en "Off",
        ja "オフ";
    pub VALUE_SYSTEM_DEFAULT =
        ko "시스템 기본",
        en "System Default",
        ja "システム既定";
    pub VALUE_UNLIMITED =
        ko "무제한",
        en "Unlimited",
        ja "無制限";
    pub VALUE_CENTER =
        ko "가운데",
        en "Center",
        ja "中央";
    /// The GFDM same-lane gap row at each difficulty's own value.
    pub VALUE_BY_DIFFICULTY =
        ko "난이도별",
        en "By Difficulty",
        ja "難易度別";
    /// A row that does not apply to the selected song's key mode.
    pub VALUE_NOT_APPLICABLE =
        ko "해당 없음",
        en "N/A",
        ja "対象外";
    /// Resolution label when the window size matches no preset.
    pub RESOLUTION_CUSTOM =
        ko "사용자 지정",
        en "Custom",
        ja "カスタム";
    pub DISPLAY_WINDOWED =
        ko "창 모드",
        en "Windowed",
        ja "ウィンドウモード";
    pub DISPLAY_BORDERLESS =
        ko "테두리 없는 창",
        en "Borderless Window",
        ja "ボーダーレスウィンドウ";
    pub DISPLAY_FULLSCREEN =
        ko "전체 화면",
        en "Fullscreen",
        ja "フルスクリーン";
    pub GPU_AUTO =
        ko "자동",
        en "Auto",
        ja "自動";
    /// Backend name, kept in English.
    pub GPU_WARP =
        ko "WARP (CPU)",
        en "WARP (CPU)",
        ja "WARP (CPU)";
    pub TRACK_BGA_OFF =
        ko "꺼짐 (0%)",
        en "Off (0%)",
        ja "オフ (0%)";
    pub TRACK_BGA_LOW =
        ko "낮음 (25%)",
        en "Low (25%)",
        ja "低 (25%)";
    pub TRACK_BGA_MEDIUM =
        ko "보통 (50%)",
        en "Medium (50%)",
        ja "中 (50%)";
    pub TRACK_BGA_HIGH =
        ko "높음 (75%)",
        en "High (75%)",
        ja "高 (75%)";
    /// `{}` is the graphics backend; the note follows it.
    pub VALUE_AFTER_RESTART =
        ko "{} (재시작 후 적용)",
        en "{} (applies after restart)",
        ja "{}（再起動後に適用）";
    /// `{}` is the FPS number.
    pub VALUE_AXIS =
        ko "축 {}",
        en "Axis {}",
        ja "軸 {}";
    pub VALUE_FPS =
        ko "{} FPS",
        en "{} FPS",
        ja "{} FPS";
    /// `{}` is the LN rule AUTO resolves to for the highlighted song.
    pub VALUE_AUTO_RESOLVED =
        ko "자동 ({})",
        en "Auto ({})",
        ja "自動 ({})";
    /// `{}` is the green number in milliseconds.
    pub VALUE_MS =
        ko "{} ms",
        en "{} ms",
        ja "{} ms";
    /// Option chip above PLAY; `{}` is the green number in milliseconds.
    pub CHIP_GREEN =
        ko "속도 {}",
        en "Speed {}",
        ja "速度 {}";
    /// Option chip above PLAY; `{}` is the arrangement ("6K", "OFF").
    pub CHIP_ARRANGE =
        ko "편곡 {}",
        en "Arrange {}",
        ja "アレンジ {}";
    /// Modal footer hints.
    pub HINT_MOVE =
        ko "이동",
        en "Move",
        ja "移動";
    pub HINT_CHANGE =
        ko "변경",
        en "Change",
        ja "変更";
    pub HINT_CLOSE =
        ko "닫기",
        en "Close",
        ja "閉じる";
    pub HINT_START =
        ko "시작",
        en "Start",
        ja "開始";
    pub HINT_SELECT =
        ko "선택",
        en "Select",
        ja "選択";

    // Help sentences: one line under the highlighted row (plain Korean).
    pub HELP_GREEN =
        ko "그린 넘버라고도 해요. 노트가 화면에 나타나서 판정선에 닿기까지의 시간이에요. 작을수록 빨라요. 레인 커버를 바꿔도 유지돼요.",
        en "Also called the green number. Time from a note appearing on screen to reaching the judge line. Lower is faster. It stays the same when the lane cover changes.",
        ja "緑数字とも呼びます。ノーツが画面に現れてから判定ラインに届くまでの時間です。小さいほど速くなります。レーンカバーを変えても保たれます。";
    pub HELP_SPEED_ANCHOR =
        ko "노트 속도를 어느 BPM에 맞출지예요. 주 BPM은 곡에서 가장 오래 유지되는 BPM이에요. 다른 BPM에서는 노트가 더 빠르거나 느려져요.",
        en "Which BPM the note speed holds at. Main BPM is the one the song stays at longest. At other BPMs the notes move faster or slower.",
        ja "ノーツ速度をどの BPM に合わせるかです。メイン BPM は曲中で最も長く続く BPM です。ほかの BPM ではノーツが速く、または遅くなります。";
    pub HELP_LANE_COVER =
        ko "레인 위쪽을 가려 노트가 보이는 구간을 줄여요. 0%는 가리지 않아요. 플레이 중 F10, F11로도 바꿀 수 있어요.",
        en "Hides the top of the lane to shorten the visible note area. 0% hides nothing. You can also change it while playing with F10 and F11.",
        ja "レーン上部を隠して、ノーツが見える範囲を短くします。0% は隠しません。プレイ中に F10、F11 でも変えられます。";
    pub HELP_MODIFIER =
        ko "노트 배치를 바꿔요. 미러는 좌우를 뒤집고, 랜덤 계열은 레인 순서를 섞어요.",
        en "Changes the note arrangement. Mirror flips left and right; random types shuffle the lane order.",
        ja "ノーツの並びを変えます。ミラーは左右を反転し、ランダム系はレーンの順番を入れ替えます。";
    pub HELP_GAUGE =
        ko "점수 게이지의 방식이에요. EASY와 GROOVE는 관대하고, HARD와 HAZARD는 실수에 엄격해요.",
        en "The score gauge style. EASY and GROOVE are forgiving; HARD and HAZARD punish mistakes.",
        ja "スコアゲージの方式です。EASY と GROOVE は寛容で、HARD と HAZARD はミスに厳しくなります。";
    pub HELP_LN_MODE =
        ko "롱노트 판정 방식이에요. AUTO는 곡 데이터에 맞추고, LN과 CN은 어떤 곡이든 그 방식으로 고정해요.",
        en "How long notes are judged. AUTO follows the chart; LN and CN lock every chart to that style.",
        ja "ロングノーツの判定方式です。AUTO は譜面に従い、LN と CN はどの譜面でもその方式に固定します。";
    pub HELP_AUTO_PLAY =
        ko "켜면 키를 누르지 않아도 곡이 끝까지 연주돼요. 자동 플레이 결과는 기록으로 저장되지 않아요.",
        en "Plays the song to the end without key presses. Auto Play results are not saved as records.",
        ja "キー入力なしで最後まで演奏します。オートプレイの結果は記録に保存されません。";
    pub HELP_START_MEASURE =
        ko "이 마디부터 곡을 시작해요. 0이면 처음부터예요. 0이 아니면 연습으로 처리되어 기록되지 않아요.",
        en "Starts the song at this measure. 0 starts from the beginning. Any other value counts as practice and is not saved.",
        ja "この小節から曲を始めます。0 なら最初から始まります。0 以外のときは練習扱いとなり記録されません。";
    pub HELP_ARRANGE_LANES =
        ko "켜면 채보를 이 키 수로 레인을 다시 짜서 열어요. BMS, 디스크의 IIDX, pop'n, GFDM 채보에 쓰고 더블 플레이 채보는 양쪽 노트를 한데 모아서 짜요. 편곡 채보의 기록은 원본과 따로 남아요.",
        en "Opens charts with their lanes laid out again for this many keys: BMS and disc IIDX, pop'n and GFDM charts. Double play charts put both sides' notes on the one set of lanes. Arranged charts keep their own records.",
        ja "譜面をこのキー数にレーンを組み直して開きます。BMS と、ディスクの IIDX・pop'n・GFDM の譜面に使えます。ダブルプレイの譜面は両側のノーツを一つにまとめて組みます。アレンジ譜面の記録は元の譜面と別に残ります。";
    pub HELP_ARRANGE_PRESET =
        ko "자동: 채보의 파트, 키 수, 빠르기를 보고 편곡 규칙을 골라요.",
        en "Auto: chooses the arrangement rules by each chart's part, keys and density.",
        ja "自動: 譜面のパート・キー数・速さを見てアレンジのルールを選びます。";
    pub HELP_ARRANGE_PRESET_FLOW =
        ko "흐름: 사람이 짠 채보처럼 한 손으로 조금 이어 치고, 동시치기는 양손으로, 2연타는 같은 레인에 둬요.",
        en "Flow: like a hand-made chart. Short runs on one hand, chords on both hands, doubles on one lane.",
        ja "流れ: 人が作った譜面のように、片手で少し続け、同時押しは両手に、2連打は同じレーンに置きます。";
    pub HELP_ARRANGE_PRESET_ALT =
        ko "양손 교대: 빠른 노트를 양손에 번갈아 놓고, 같은 레인을 빠르게 다시 치지 않아요.",
        en "Alternate: quick notes go hand to hand, and no lane is hit twice quickly.",
        ja "両手交互: 速いノーツを両手に交互に置き、同じレーンを速く続けて押しません。";
    pub HELP_ARRANGE_PRESET_EASY =
        ko "쉬움: 흐름과 같고, 150ms보다 촘촘한 노트는 약한 박부터 자동 소리로 돌려요.",
        en "Easy: Flow, with notes closer than 150 ms becoming auto sounds, weak beats first.",
        ja "やさしい: 流れと同じで、150ms より細かいノーツは弱拍から自動の音にします。";
    pub HELP_ARRANGE_PRESET_SESSION =
        ko "세션: 흐름과 같고, GFDM 채보에서는 이 파트가 쉬는 곳에서 다른 파트의 노트도 쳐요.",
        en "Session: Flow, and on GFDM charts the other parts' notes come in where this part rests.",
        ja "セッション: 流れと同じで、GFDM の譜面ではこのパートが休むところで他のパートのノーツも演奏します。";
    pub HELP_ARRANGE_PRESET_SONG =
        ko "곡 구성: 흐름과 같지만 곡을 네 마디 프레이즈로 나눠요. 드럼은 악기마다 곡 내내 자기 레인(빠른 연타만 옆 레인)을 지키고, 8K 심벌 트리거는 센 구간일수록 많아지고, 필인은 레인을 왼쪽에서 오른쪽으로 훑어요.",
        en "Song: Flow, with the song in four-bar phrases. Each drum keeps its own lane through the song (the one beside it only for quick hits); 8K cymbal triggers grow with the song, and fills sweep the lanes left to right.",
        ja "曲構成: 流れと同じですが、曲を4小節のフレーズに分けます。ドラムは楽器ごとに曲を通して自分のレーン(速い連打だけ隣のレーン)を守り、8K のシンバルトリガーは盛り上がるほど増え、フィルはレーンを左から右へなぞります。";
    pub HELP_ARRANGE_PRESET_NN =
        ko "신경망: 사람이 만든 4K, 6K, 8K 채보로 학습한 신경망이 레인을 골라요. 다른 세부 설정은 쓰지 않고, 시드를 바꾸면 다른 채보가 나와요.",
        en "Neural: a network trained on hand-made 4K, 6K and 8K charts picks the lanes. The other settings are not used; another seed gives another chart.",
        ja "ニューラル: 人が作った 4K・6K・8K の譜面で学習したネットワークがレーンを選びます。ほかの詳細設定は使わず、シードを変えると別の譜面になります。";
    pub HELP_ARRANGE_PRESET_NNR =
        ko "신경망+규칙: 신경망이 고르되, 한 레인 연타와 한 손에 몰린 빠른 노트를 피해요. 시드를 바꾸면 다른 채보가 나와요.",
        en "Neural + rules: the network picks the lanes but avoids quick repeats on one lane and fast runs on one hand. Another seed gives another chart.",
        ja "ニューラル+ルール: ネットワークが選びつつ、同じレーンの連打と片手に偏った速いノーツを避けます。シードを変えると別の譜面になります。";
    pub HELP_ARRANGE_PRESET_CP =
        ko "복사: 사람이 만든 여러 채보에 함께 나오는 조각 중 리듬이 같은 것(반 마디, 4분의 1 마디, 8분의 1 마디)을 찾아 레인을 그대로 가져와요. 시드를 바꾸면 다른 채보가 나와요.",
        en "Copied: lanes taken as they are from pieces that several hand-made charts share, with the same rhythm (half a bar, a quarter or an eighth). Another seed gives another chart.",
        ja "コピー: 人が作った多くの譜面に共通する部分からリズムが同じもの(半小節、4分の1小節、8分の1小節)を探し、レーンをそのまま持ってきます。シードを変えると別の譜面になります。";
    pub HELP_ARRANGE_PRESET_ORIG =
        ko "원본: 원래 채보의 레인을 순서 그대로 옮겨요. 7키는 6K나 8K로, 5키는 6K로 가고, 이웃한 두 건반이 한 레인을 나눠 써요. 8K에서는 스크래치와 화음의 양 끝 건반이 트리거로 가요. 다른 채보와 4K는 복사로 짜요.",
        en "Original: the original chart's lanes carried over in order. 7 keys go to 6K or 8K and 5 keys to 6K, two neighbour keys sharing a lane. On 8K the scratch and a chord's outermost keys go to the triggers. Other charts and 4K are laid out as Copied.",
        ja "原譜: 元の譜面のレーンを順番どおりに移します。7鍵は6Kか8Kへ、5鍵は6Kへ行き、隣り合う2つの鍵盤が1つのレーンを分け合います。8Kではスクラッチと和音の両端の鍵盤がトリガーになります。ほかの譜面と4Kはコピーで組みます。";
    pub HELP_ARRANGE_PRESET_PAT =
        ko "패턴: 반 마디씩 짜요. 앞에 나온 소리는 같은 레인으로 반복하고, 새 구간은 계단, 트릴, 겹계단, 동치트릴 같은 모양으로 놓은 뒤 한 레인 연타와 억지 따닥이를 고쳐요. 8K는 바깥 레인에 트리거 층(트릴, 양쪽 동시)을 깔고, 센 박에 소리 없는 노트를 더해 동시치기를 늘려요. 시드를 바꾸면 다른 채보가 나와요.",
        en "Patterns: laid out half a bar at a time. Sounds that came before come back on the same lanes; new parts take shapes such as stairs, trills, split stairs and jumptrills, then quick repeats on one lane and forced double hits are fixed. On 8K the outer lanes carry a trigger layer (trills, both at once), and strong beats get soundless notes for more chords. Another seed gives another chart.",
        ja "パターン: 半小節ずつ組みます。前に出た音は同じレーンで繰り返し、新しい部分は階段、トリル、ずれ階段、同時トリルなどの形で置いてから、同じレーンの連打と無理な二連打を直します。8Kでは外側のレーンにトリガーの層(トリル、両側同時)を敷き、強い拍に音のないノーツを足して同時押しを増やします。シードを変えると別の譜面になります。";
    pub HELP_ARRANGE_PRESET_INT =
        ko "의도: 8K에서 건반이 부르고 트리거가 대답해요. 음이 분명한 소리는 건반에 높을수록 오른쪽으로 놓고, 한쪽으로 달리는 선율은 계단으로 쳐요. 음이 없는 소리와 선율 사이의 낮은 찍기는 트리거로 대답해요(마디 앞 반은 왼쪽, 뒤 반은 오른쪽). 구르는 드럼은 트리거 트릴, 박마다 깔리는 소리는 자동으로 둬요. 곡 앞부분에서는 대답이 가벼워요. 다른 키 수와 GFDM은 자동으로 짜요.",
        en "Intent: on 8K the keys call and the triggers answer. Sounds with a clear pitch go on the keys, higher further right, and a melody running one way plays as stairs. Sounds with no pitch, and low stabs between a melody's notes, answer on the triggers (a bar's first half left, its second half right). A rolling drum trills between the triggers, and a sound that keeps the beat plays by itself. Early in the song the answers are lighter. Other key counts and GFDM are laid out as Auto.",
        ja "意図: 8Kで鍵盤が呼び、トリガーが答えます。音の高さがはっきりした音は鍵盤に高いほど右へ置き、一方へ走る旋律は階段で弾きます。高さのない音と旋律の間の低い音はトリガーで答えます(小節の前半は左、後半は右)。転がるドラムはトリガーのトリル、拍ごとに鳴る音は自動にします。曲の前半では答えが軽くなります。ほかのキー数とGFDMは自動で組みます。";
    pub HELP_ARRANGE_PRESET_CUSTOM =
        ko "직접 설정: 고급 옵션에서 고른 규칙을 그대로 써요.",
        en "Custom: uses the rules chosen in the advanced options as they are.",
        ja "カスタム: 詳細オプションで選んだルールをそのまま使います。";
    pub HELP_ARRANGE_LN =
        ko "GFDM 기타, 베이스 채보에서, 키음이 길게 울리는 노트를 롱노트로 만들어요. 길이는 키음 길이를 따르고, 1.5초를 넘거나 다음 노트에 닿으면 줄여요. 자동 프리셋은 켜요.",
        en "GFDM guitar and bass charts: notes whose sound rings long become long notes, as long as the sound, cut at 1.5 s or before the next note. The automatic preset turns it on.",
        ja "GFDM のギター・ベースの譜面で、キー音が長く鳴るノーツをロングノーツにします。長さはキー音に合わせ、1.5秒を超えるときや次のノーツに届くときは短くします。自動プリセットではオンです。";
    pub HELP_ARRANGE_ADVANCED =
        ko "편곡 규칙을 하나씩 보고 바꿀 수 있게 펼쳐요. 규칙을 바꾸면 프리셋이 직접 설정으로 바뀌어요.",
        en "Shows the arrangement rules one by one so they can be changed. Changing one makes the preset Custom.",
        ja "アレンジのルールを一つずつ見て変えられるように開きます。ルールを変えるとプリセットがカスタムになります。";
    pub HELP_ARRANGE_PITCH =
        ko "기타와 베이스에서 낮은 음은 왼쪽, 높은 음은 오른쪽 레인에 놓아요. 끄면 원래 프렛 자리를 따라요.",
        en "Guitar and bass: low notes go to the left lanes, high notes to the right. Off follows the original frets.",
        ja "ギター・ベースで低い音を左、高い音を右のレーンに置きます。オフなら元のフレットの位置に従います。";
    pub HELP_ARRANGE_HOME =
        ko "드럼에서 북마다 자기 레인을 정해 두어요. 끄면 어느 북이든 아무 레인에나 놓여요.",
        en "Drums: each drum gets its own lane. Off lets any drum go on any lane.",
        ja "ドラムで太鼓ごとに決まったレーンを使います。オフならどの太鼓もどのレーンにも置かれます。";
    pub HELP_ARRANGE_STICK =
        ko "드럼에서 같은 북을 빠르게 이어 치면 자기 레인과 옆 레인을 번갈아 쳐요.",
        en "Drums: a drum hit again quickly goes between its lane and the one next to it.",
        ja "ドラムで同じ太鼓を速く続けて打つと、自分のレーンと隣のレーンを交互に打ちます。";
    pub HELP_ARRANGE_TRILL =
        ko "같은 음이나 같은 북을 빠르게 이어 치면 바로 옆 레인으로 옮겨요.",
        en "A sound or drum hit again quickly moves to the lane right next to the last one.",
        ja "同じ音や同じ太鼓を速く続けると、すぐ隣のレーンに移します。";
    pub HELP_ARRANGE_BAL =
        ko "한 레인이나 한 손에 노트가 몰리지 않게 해요.",
        en "Keeps notes from piling up on one lane or one hand.",
        ja "ノーツが一つのレーンや片手に偏らないようにします。";
    pub HELP_ARRANGE_HAND =
        ko "빠르게 이어지는 노트가 한 손에만 몰리지 않게 양손으로 나눠요.",
        en "Splits quick runs between both hands instead of keeping them on one.",
        ja "速く続くノーツが片手に偏らないよう、両手に分けます。";
    pub HELP_ARRANGE_VARY =
        ko "같은 마디가 다시 나오면 레인 배치를 뒤집거나 옮겨서 다르게 놓아요.",
        en "When a bar comes again, lays it out differently: mirrored or moved over.",
        ja "同じ小節がまた来ると、レーンの配置を反転したりずらしたりして変えます。";
    pub HELP_ARRANGE_EDGE =
        ko "8K에서 맨 바깥 두 레인에는 마디 첫 박, 심벌, 강박의 베이스, 긴 노트 같은 강세만 띄엄띄엄 놓아요.",
        en "8K: only accents (a bar's first beat, cymbals, kicks on strong beats, long notes) go on the two outer lanes, spaced apart.",
        ja "8K で一番外側の2レーンには、小節の頭・シンバル・強拍のバス・長いノーツなどのアクセントだけを間を空けて置きます。";
    pub HELP_ARRANGE_RUN =
        ko "양손 나누기가 켜져 있을 때, 빠른 노트가 한 손에 이만큼까지는 이어져도 돼요. 2~3이면 계단 모양이 나와요.",
        en "With Split Hands on, this many quick notes may stay on one hand. 2 or 3 lets stairs form.",
        ja "両手に分けるがオンのとき、速いノーツがこの数までは片手で続いてもかまいません。2〜3 で階段の形が出ます。";
    pub HELP_ARRANGE_SPLIT =
        ko "노트 두 개가 함께 나오면 양손에 하나씩 놓아요. 6K와 8K에서는 이웃한 레인도 피해요.",
        en "Two notes together go one to each hand; in 6K and 8K they also avoid lanes side by side.",
        ja "ノーツが2つ同時に来ると、両手に1つずつ置きます。6K と 8K では隣り合うレーンも避けます。";
    pub HELP_ARRANGE_JJ =
        ko "같은 소리가 빠르게 두 번 나오면 같은 레인에 두 번 놓아요. 세 번째부터는 다른 레인으로 가요.",
        en "A sound played twice quickly stays on one lane both times; a third hit moves to another lane.",
        ja "同じ音が速く2回続くと、同じレーンに2回置きます。3回目からは別のレーンに移ります。";
    pub HELP_ARRANGE_FIG =
        ko "같은 소리가 빠르게 네 번 넘게 이어지면 계단이나 지그재그 같은 한 박짜리 도형으로 놓아요. 마디마다 도형이 바뀌어요.",
        en "A sound repeated quickly four times or more is laid out as a one-beat figure such as stairs or a zigzag; the figure changes each bar.",
        ja "同じ音が速く4回以上続くと、階段やジグザグなど1拍の図形に置きます。小節ごとに図形が変わります。";
    pub HELP_ARRANGE_MOTIF =
        ko "같은 마디가 다시 나오면 처음과 같은 손으로 치게 놓아요. 느린 채보는 레인까지 같게 둬요.",
        en "When a bar comes again it is played with the same hands as the first time; slow charts keep the lanes too.",
        ja "同じ小節がまた来ると、最初と同じ手で押すように置きます。遅い譜面はレーンも同じにします。";
    pub HELP_ARRANGE_ACC =
        ko "기타와 베이스에서, 드럼이 스네어나 심벌을 치는 박에는 노트 두 개를, 드럼이 없는 약한 자리의 화음은 하나만 놓아요.",
        en "Guitar and bass: two notes on beats where the drums hit a snare or cymbal, and one note for chords on weak places with no drum.",
        ja "ギターとベースで、ドラムがスネアやシンバルを鳴らす拍にはノーツを2つ、ドラムのない弱いところの和音は1つだけ置きます。";
    pub HELP_ARRANGE_EVEN =
        ko "기타와 베이스에서, 빠른 구간의 동시치기는 줄이고 느린 구간의 박에는 노트를 더해서 곡 전체의 밀도를 고르게 해요.",
        en "Guitar and bass: fewer notes together where the chart is fast and a second note on the beats where it is slow, so the density stays level through the song.",
        ja "ギターとベースで、速いところの同時押しを減らし、遅いところの拍にノーツを足して、曲全体の密度をそろえます。";
    pub HELP_ARRANGE_FLIP =
        ko "박자를 잡는 소리(킥)가 같은 모양으로 다시 나오는 마디마다 한 번씩 걸러 반대쪽 레인에 놓아요. 그 마디의 다른 노트는 그대로 둬요.",
        en "The sound that keeps the beat (the kick) goes to the other side of the lanes every other time its pattern in a bar comes back. The bar's other notes stay where they are.",
        ja "拍を刻む音(キック)が同じ形でまた出る小節では、1回おきに反対側のレーンに置きます。その小節のほかのノーツはそのままです。";
    pub HELP_ARRANGE_TRIG =
        ko "8K에서 맨 바깥 두 레인에 박 위의 강세(스네어, 심벌, 긴 음)를 좌우로 번갈아 놓아요. 켜면 바깥 레인 줄 대신 써요.",
        en "8K: accents on the beat (snares, cymbals, long notes) go on the two outer lanes, side to side. Used instead of Outer Lanes.",
        ja "8K で一番外側の2レーンに、拍の上のアクセント(スネア・シンバル・長い音)を左右交互に置きます。オンにすると外側のレーンの代わりに使います。";
    pub HELP_ARRANGE_THIN =
        ko "노트 사이가 이보다 좁으면 약한 박의 노트를 자동 소리로 돌려요. 강박, 화음, 음이 바뀌는 곳은 남기고, 소리는 그대로 다 나요.",
        en "Where notes are closer than this, weak-beat notes become auto sounds; strong beats, chords and pitch changes stay, and every sound still plays.",
        ja "ノーツの間がこれより狭いと、弱拍のノーツを自動の音にします。強拍・和音・音が変わるところは残し、音はすべてそのまま鳴ります。";
    pub HELP_ARRANGE_MIX =
        ko "GFDM 채보에서, 이 파트가 쉬는 곳에 다른 파트(드럼이나 기타)의 노트를 그 자리, 그 소리 그대로 가져와요. 클수록 많이 가져와요.",
        en "GFDM charts: brings other parts' notes (drums or guitar) in where this part rests, at their own times with their own sounds. Higher brings more.",
        ja "GFDM の譜面で、このパートが休むところに、他のパート(ドラムやギター)のノーツをその位置・その音のまま持ってきます。大きいほど多く持ってきます。";
    pub HELP_ARRANGE_JACK =
        ko "같은 레인을 이보다 빨리 다시 치지 않게 해요. 난이도별은 쉬운 채보부터 250ms, 180ms, 125ms예요(GFDM은 BASIC, ADVANCED, EXTREME, 그 밖에는 NORMAL까지, HYPER, 그 위).",
        en "Avoids hitting a lane again sooner than this. By Difficulty is 250 ms, 180 ms and 125 ms from the easiest chart up (GFDM: BASIC, ADVANCED, EXTREME; others: up to NORMAL, HYPER, above).",
        ja "同じレーンをこれより速く打ち直さないようにします。難易度別はやさしい譜面から 250ms、180ms、125ms です(GFDM は BASIC・ADVANCED・EXTREME、ほかは NORMAL まで・HYPER・その上)。";
    pub HELP_ARRANGE_NOISE =
        ko "레인을 고를 때 섞는 무작위의 양이에요. 0이면 늘 같은 배치이고, 클수록 시드마다 배치가 달라져요.",
        en "How much randomness goes into choosing lanes. At 0 the layout is always the same; higher values vary it by seed.",
        ja "レーンを選ぶときに混ぜるランダムの量です。0 なら常に同じ配置で、大きいほどシードごとに配置が変わります。";
    pub HELP_ARRANGE_SEED =
        ko "무작위 배치와 반복 바꾸기를 정하는 수예요. 같은 시드면 늘 같은 채보가 나와요. 무작위 양이 0이고 반복 바꾸기가 꺼져 있으면 쓰지 않아요.",
        en "The number that decides the random layout and the varied repeats. The same seed always gives the same chart. Unused when Randomness is 0 and Vary Repeats is off.",
        ja "ランダムな配置と繰り返しの変え方を決める数です。同じシードなら常に同じ譜面になります。ランダムの量が 0 で繰り返しを変えるがオフのときは使いません。";

    // Settings screen (its title is SETTINGS above).
    pub HELP_DISPLAY_MODE =
        ko "창 모드, 테두리 없는 창, 전체 화면 중에서 골라요. 바로 적용돼요.",
        en "Choose windowed, borderless window, or fullscreen. Applies immediately.",
        ja "ウィンドウ、ボーダーレスウィンドウ、フルスクリーンから選びます。すぐに反映されます。";
    pub HELP_RESOLUTION =
        ko "창 크기나 전체 화면 해상도를 골라요. 창 모드는 16:9 크기만 고를 수 있어요.",
        en "Choose the window size or the fullscreen resolution. Windowed mode only offers 16:9 sizes.",
        ja "ウィンドウサイズまたはフルスクリーンの解像度を選びます。ウィンドウでは 16:9 のサイズだけ選べます。";
    pub HELP_GRAPHICS =
        ko "그림을 그리는 장치예요. 자동은 그래픽 카드를 쓰고, WARP는 CPU로 그려요. 바꾸면 재시작 후 적용돼요.",
        en "The drawing device. Auto uses the graphics card; WARP draws on the CPU. Applies after restart when changed.",
        ja "描画に使う装置です。自動はグラフィックカードを使い、WARP は CPU で描画します。変更すると再起動後に反映されます。";
    pub HELP_TARGET_FPS =
        ko "플레이 화면의 최대 프레임이에요. 무제한은 제한하지 않고, 60은 화면 주사율에 맞춰요.",
        en "Maximum frame rate of the play screen. Unlimited does not cap it; 60 matches the display refresh rate.",
        ja "プレイ画面の最大フレームレートです。無制限は制限せず、60 はディスプレイの更新レートに合わせます。";
    pub HELP_MASTER_VOLUME =
        ko "모든 소리의 전체 크기예요. 아래 세 볼륨에 곱해지며, 최대 200%까지 올릴 수 있어요.",
        en "Overall volume for all sound. It multiplies the three volumes below and can go up to 200%.",
        ja "すべての音をまとめた音量です。下の 3 つの音量に掛けられ、200% まで上げられます。";
    pub HELP_BGM_VOLUME =
        ko "곡의 배경음 크기예요. 채보에 들어 있는 자동 재생 소리가 여기에 해당해요. 전체 볼륨과 함께 적용돼요.",
        en "Volume of the song's background audio, including the sounds the chart plays automatically. Applies together with Master Volume.",
        ja "曲の BGM の音量です。譜面に含まれる自動再生の音がこれにあたります。全体音量と合わせて適用されます。";
    pub HELP_KEY_VOLUME =
        ko "플레이 중 내가 누른 키의 소리 크기예요. 판정된 노트의 소리도 여기에 해당해요. 자동 플레이 소리는 배경음이에요.",
        en "Volume of the key sounds you play during a song, including the sounds of notes you hit. Auto Play sounds count as background audio.",
        ja "プレイ中に押したキーの音量です。判定されたノーツの音もここに含まれます。オートプレイの音は BGM 扱いです。";
    pub HELP_SFX_VOLUME =
        ko "메뉴 효과음과 징글의 크기예요. 곡 미리듣기는 배경음 볼륨을 따라요.",
        en "Volume of menu sound effects and jingles. Song preview follows the BGM volume.",
        ja "メニューの効果音とジングルの音量です。曲の試聴は BGM 音量に従います。";
    pub HELP_AUDIO_DEVICE =
        ko "소리를 낼 장치예요. 메뉴 소리는 바로, 플레이는 다음 곡부터 바뀌어요. 장치가 없으면 시스템 기본으로 내요.",
        en "Where sound plays. Menus switch at once, play from the next song. If the device is gone, the system default is used.",
        ja "音を出すデバイスです。メニューはすぐに、プレイは次の曲から変わります。デバイスがないときはシステム既定を使います。";
    pub HELP_JUDGE_OFFSET =
        ko "판정 시각을 앞뒤로 옮겨서 판정 결과가 바뀌어요. 범위는 -100에서 +100 ms예요. 화면만 옮기려면 비주얼 오프셋을 써요.",
        en "Shifts judge timing earlier or later, which changes judge results. Range is -100 to +100 ms. To move only the picture, use Visual Offset.",
        ja "判定の時刻を前後にずらし、判定結果を変えます。範囲は -100 から +100 ms です。映像だけをずらすには表示オフセットを使います。";
    pub HELP_VISUAL_OFFSET =
        ko "노트를 그리는 위치만 앞뒤로 옮겨요. 양수면 노트가 더 일찍 보여요. 판정과 소리 타이밍은 바뀌지 않아요.",
        en "Shifts only where notes are drawn. A positive value shows notes sooner. Judge and sound timing do not change.",
        ja "ノーツを描く位置だけを前後にずらします。プラスにするとノーツが早く見えます。判定と音のタイミングは変わりません。";
    pub HELP_JUDGE_POSITION =
        ko "판정과 콤보 글자가 판정선에서 얼마나 떨어져 보일지 정해요. 위가 기본이에요.",
        en "How far the judge and combo text sit from the judge line. Upper is the default.",
        ja "判定とコンボの文字が判定ラインからどれだけ離れて見えるかを決めます。既定は上です。";
    pub HELP_NOTE_SIZE =
        ko "싱글 플레이의 레인 너비를 90%에서 120%까지 바꿔요. 더블 플레이는 그대로예요.",
        en "Changes the lane width in single play from 90% to 120%. Double play does not change.",
        ja "シングルプレイのレーン幅を 90% から 120% の間で変えます。ダブルプレイは変わりません。";
    pub HELP_REDUCE_FLASHES =
        ko "빨간 경고 번쩍임, 판정 불빛, 배너의 빛 줄기와 흔들림을 줄여요. 판정과 소리는 그대로예요.",
        en "Reduces the red warning flash, judge lights, and the banner's light rays and shaking. Judgement and sound stay the same.",
        ja "赤い警告の点滅、判定の光、バナーの光の筋と揺れを抑えます。判定と音は変わりません。";

    pub ROW_EDITION_SAME_SOURCE =
        ko "같은 출처에 판 같이 적용",
        en "Editions Follow Source",
        ja "同じ出所の曲にも版を適用";

    pub HELP_EDITION_SAME_SOURCE =
        ko "곡 메뉴에서 판을 고르면, 같은 폴더 묶음이나 패키지에서 온 다른 곡도 그 출처의 판으로 쳐요. 끄면 고른 곡만 바뀌어요.",
        en "Choosing an edition in the song menu also picks the same source's edition for the other songs it has. Off: only that song changes.",
        ja "曲メニューで版を選ぶと、同じフォルダーやパッケージから来たほかの曲もその版でプレイします。オフにすると選んだ曲だけが変わります。";

    pub ROW_REDUCE_MOTION =
        ko "모션 줄이기",
        en "Reduce Motion",
        ja "アニメーションを減らす";

    pub HELP_REDUCE_MOTION =
        ko "화면 전환을 페이드로 바꾸고, 배경의 움직임과 제목 효과를 멈추고, 목록 스크롤을 바로 옮겨요. 기능은 그대로예요.",
        en "Uses a plain fade between screens, stops the moving backgrounds and title effects, and snaps list scrolling. Gameplay is unaffected.",
        ja "画面の切り替えをフェードにし、背景の動きとタイトルの演出を止め、スクロールのアニメーションをなくします。機能は変わりません。";

    pub ROW_HIGH_CONTRAST =
        ko "노트 대비 높이기",
        en "High-Contrast Notes",
        ja "ハイコントラストノーツ";

    pub HELP_HIGH_CONTRAST =
        ko "노트를 더 밝고 선명한 색과 굵은 테두리로 그려요. 판정선은 두껍게, 흔들림 없이 그려지고, 레인 구분선도 더 밝게 그려져요.",
        en "Draws notes in stronger colors with a thick outline, a thicker judge line that does not pulse, and brighter lane dividers.",
        ja "ノーツを濃い色と太い縁取りで描きます。判定ラインは太く、脈動しません。レーンの区切りも明るくなります。";

    pub ROW_UI_SCALE =
        ko "UI 크기",
        en "UI Scale",
        ja "UIサイズ";

    pub HELP_UI_SCALE =
        ko "메뉴와 설정 화면의 글자와 버튼 크기를 80%~150%로 조절해요. 바로 적용돼요.",
        en "Sets the size of menu text and controls, from 80% to 150%. Applies at once.",
        ja "メニューの文字とボタンの大きさを80%～150%で調整します。すぐに反映されます。";
    pub HELP_PLAYFIELD =
        ko "플레이필드를 화면 가운데, 왼쪽, 오른쪽 중 어디에 둘지 정해요.",
        en "Places the playfield in the center, on the left, or on the right of the screen.",
        ja "プレイフィールドを画面の中央、左、右のどこに置くか決めます。";
    pub HELP_SCRATCH =
        ko "스크래치 레인을 왼쪽이나 오른쪽 가장자리에 둬요. 5+1K, 7+1K, 8K에서만 적용돼요.",
        en "Puts the scratch lane on the left or right edge. Applies only to 5+1K, 7+1K and 8K.",
        ja "スクラッチレーンを左右の端のどちらに置くか決めます。5+1K、7+1K、8K でのみ適用されます。";
    pub HELP_BGA =
        ko "곡의 배경 영상과 이미지를 보여 줘요. 끄면 이 파일들을 읽지 않아 메모리와 CPU를 아껴요.",
        en "Shows the song's background movies and images. Off skips reading these files, saving memory and CPU.",
        ja "曲の背景動画と画像を表示します。オフにするとこれらのファイルを読まないため、メモリと CPU を節約できます。";
    pub HELP_KEY_HINT =
        ko "플레이 화면 아래의 키 안내 줄을 정해요. 처음 3초만이면 시작 뒤 3초 동안만 보이고 사라져요.",
        en "Sets the key hint line under the play screen. First 3 seconds shows it for three seconds after the start, then hides it.",
        ja "プレイ画面の下に出すキーヒントの表示を決めます。最初の3秒だけは、開始後3秒間だけ表示して消えます。";
    pub HELP_TRACK_BGA =
        ko "배경 영상과 이미지를 화면 배경에 얼마나 진하게 비출지 정해요. 꺼짐이면 보이지 않아요.",
        en "How strongly the background movie and images show behind the playfield. Off hides them.",
        ja "背景の動画と画像をプレイフィールドの後ろにどれだけ濃く映すかを決めます。オフなら表示しません。";
    pub HELP_KEY_LAYOUT =
        ko "선택한 곡의 키 모드에서 쓸 키 배치를 골라요. ENTER로 키 설정 화면을 열어요.",
        en "Chooses the key layout for the selected song's key mode. Press ENTER to open Key Config.",
        ja "選んだ曲のキーモードで使うキー配置を選びます。ENTER でキー設定画面を開きます。";
    pub HELP_TURNTABLE =
        ko "컨트롤러에서 스크래치로 쓸 축이에요. 축 번호는 장치마다 달라요. 게임패드 스틱이 스크래치를 누르면 끄기로 두세요.",
        en "The controller axis played as the scratch. Axis numbers differ per device. Turn it off if a gamepad stick keeps pressing the scratch.",
        ja "コントローラーでスクラッチに使う軸です。軸の番号はデバイスごとに違います。ゲームパッドのスティックがスクラッチを押すときはオフにします。";

    // Judge offset calibration (a Settings sub-screen).
    pub CALIBRATE_TITLE =
        ko "판정 오프셋 측정",
        en "Judge Offset Calibration",
        ja "判定オフセットの測定";
    pub CALIBRATE_INSTRUCTION =
        ko "소리에 맞춰 스페이스를 누르세요",
        en "Press Space in time with the sound",
        ja "音に合わせて Space を押してください";
    pub CALIBRATE_DONE_TITLE =
        ko "측정이 끝났어요",
        en "Calibration complete",
        ja "測定が終わりました";
    pub CALIBRATE_NO_AUDIO =
        ko "오디오 출력 장치를 열지 못해 측정할 수 없어요",
        en "Could not open an audio output device, so calibration is unavailable",
        ja "オーディオ出力デバイスを開けないため、測定できません";
    pub CALIBRATE_COUNT_IN =
        ko "준비",
        en "Get ready",
        ja "準備";
    pub CALIBRATE_MEASURING =
        ko "측정 중",
        en "Measuring",
        ja "測定中";
    pub CALIBRATE_PROGRESS =
        ko "진행",
        en "Progress",
        ja "進捗";
    pub CALIBRATE_MEAN =
        ko "평균",
        en "Mean",
        ja "平均";
    pub CALIBRATE_SPREAD =
        ko "편차",
        en "Spread",
        ja "ばらつき";
    pub CALIBRATE_SUGGEST =
        ko "제안값",
        en "Suggested",
        ja "推奨値";
    pub CALIBRATE_EARLY =
        ko "빠름",
        en "Early",
        ja "早い";
    pub CALIBRATE_LATE =
        ko "늦음",
        en "Late",
        ja "遅い";
    pub CALIBRATE_EXCLUDED =
        ko "제외된 입력은 흐리게 표시해요",
        en "Excluded inputs are shown faded",
        ja "除外された入力は薄く表示されます";
    pub CALIBRATE_HELP =
        ko "준비 박 네 개 뒤부터 입력을 16번 세어요. 한 박에 한 번만 세고, 150 ms보다 멀리 떨어진 입력은 무시해요.",
        en "Counts 16 presses after four count-in beats. Counts one press per beat and ignores presses more than 150 ms away.",
        ja "準備の4拍の後から入力を16回数えます。1拍に1回だけ数え、150 ms より離れた入力は無視します。";
    pub CALIBRATE_HELP_DONE =
        ko "제안값은 평균 차이의 반대 값이에요. 적용하면 판정 오프셋이 이 값이 돼요.",
        en "The suggestion is the mean offset with its sign flipped. Applying it sets the judge offset to this value.",
        ja "推奨値は平均のずれを打ち消す値です。適用すると判定オフセットがこの値になります。";
    pub CALIBRATE_HELP_NO_AUDIO =
        ko "설정은 바뀌지 않았어요. ESC로 설정 화면에 돌아가세요.",
        en "Settings were not changed. Press ESC to return to Settings.",
        ja "設定は変わっていません。ESC で設定画面に戻ってください。";
    pub CALIBRATE_APPLY =
        ko "적용",
        en "Apply",
        ja "適用";
    pub CALIBRATE_RETRY =
        ko "다시",
        en "Retry",
        ja "やり直し";
    pub CALIBRATE_CANCEL =
        ko "취소",
        en "Cancel",
        ja "キャンセル";
    pub CALIBRATE_HINT_TAP =
        ko "누르기",
        en "Tap",
        ja "入力";
    pub TOAST_CALIBRATE_APPLIED =
        ko "판정 오프셋을 {} ms로 맞췄어요",
        en "Judge offset set to {} ms",
        ja "判定オフセットを {} ms に設定しました";

    // Quit confirmation.
    pub QUIT_TITLE =
        ko "BEETLE을 종료할까요?",
        en "Quit BEETLE?",
        ja "BEETLE を終了しますか？";
    pub QUIT_NOTE =
        ko "기록과 설정은 이미 저장되어 있어요.",
        en "Your records and settings are already saved.",
        ja "記録と設定は保存済みです。";
    pub QUIT =
        ko "종료",
        en "Quit",
        ja "終了";

    // ---- Loading ------------------------------------------------------
    // Loading screen: what the song loader is doing. `{}`: items done, items.
    // Boot screen: what the library read is doing.
    pub BOOT_STAGE_SCORES =
        ko "기록을 읽는 중",
        en "Reading records",
        ja "記録を読み込んでいます";
    pub BOOT_STAGE_CACHE =
        ko "곡 목록을 읽는 중",
        en "Reading the song list",
        ja "曲リストを読み込んでいます";
    /// `{}`: chart files found so far.
    pub BOOT_STAGE_LISTING =
        ko "곡 폴더에서 채보를 찾는 중 ({}개 찾음)",
        en "Looking for charts in the song folders ({} found)",
        ja "曲フォルダで譜面を探しています（{}件）";
    pub BOOT_STAGE_PACKAGES =
        ko "설치한 곡을 읽는 중 {} / {}",
        en "Reading installed songs {} / {}",
        ja "インストールした曲を読み込んでいます {} / {}";
    pub BOOT_STAGE_DISCS =
        ko "게임 디스크를 읽는 중 {} / {}",
        en "Reading game discs {} / {}",
        ja "ゲームディスクを読み込んでいます {} / {}";
    pub BOOT_STAGE_COPIES =
        ko "같은 채보 중 불러올 것을 고르는 중",
        en "Choosing which copy of each chart to load",
        ja "同じ譜面から読み込むものを選んでいます";
    pub BOOT_STAGE_TABLES =
        ko "난이도표를 맞추는 중",
        en "Matching difficulty tables",
        ja "難易度表を照合しています";
    pub BOOT_STAGE_UNINSTALLED =
        ko "설치하지 않은 패키지를 찾는 중",
        en "Looking for packages not installed",
        ja "未インストールのパッケージを探しています";
    /// Boot screen during a full library scan. `{}`: chart files read, found.
    pub BOOT_STATUS_COUNT =
        ko "채보 파일을 읽는 중 {} / {}",
        en "Reading chart files {} / {}",
        ja "譜面ファイルを読み込んでいます {} / {}";
    pub LOADING_CHART =
        ko "채보를 읽는 중",
        en "Reading the chart",
        ja "譜面を読み込んでいます";
    pub LOADING_SOUNDS =
        ko "키음을 불러오는 중 {} / {}",
        en "Loading key sounds {} / {}",
        ja "キー音を読み込んでいます {} / {}";
    pub LOADING_IMAGES =
        ko "BGA 이미지를 불러오는 중 {} / {}",
        en "Loading BGA images {} / {}",
        ja "BGA 画像を読み込んでいます {} / {}";
    pub LOADING_VIDEOS =
        ko "BGA를 준비하는 중",
        en "Preparing the BGA",
        ja "BGA を準備しています";
    /// The load is done; the play starts in a moment.
    pub LOADING_DONE =
        ko "준비 완료",
        en "Ready",
        ja "準備完了";
    pub PRACTICE =
        ko "연습",
        en "Practice",
        ja "練習";

    // ---- Gameplay -----------------------------------------------------
    /// Beside the difficulty chip of an arranged chart: a level estimated
    /// from its notes (no table knows the chart); `{}` is the level.
    pub ESTIMATED_LEVEL =
        ko "추정 {}",
        en "Est. {}",
        ja "推定 {}";
    pub COMBO =
        ko "콤보",
        en "Combo",
        ja "コンボ";
    pub NO_BGA =
        ko "BGA 없음",
        en "No BGA",
        ja "BGA なし";
    pub PAUSED =
        ko "일시정지",
        en "Paused",
        ja "一時停止";
    pub PAUSE_RESUME =
        ko "계속하기",
        en "Resume",
        ja "再開";
    pub PAUSE_RESTART =
        ko "처음부터",
        en "Restart",
        ja "最初から";
    pub PAUSE_QUIT =
        ko "곡 선택으로",
        en "Back to Song Select",
        ja "曲選択に戻る";
    pub PAUSE_HINT =
        ko "위아래 이동   ENTER 확인   R 처음부터",
        en "Up/Down move   ENTER confirm   R restart",
        ja "上下 移動   ENTER 決定   R 最初から";
    /// Key hint line during a replay or auto play.
    pub HUD_BACK_TO_SELECT =
        ko "ESC  곡 선택으로",
        en "ESC  Back to Song Select",
        ja "ESC  曲選択に戻る";
    /// Key hint line while playing; `{}` is the key layout.
    pub HUD_KEYS =
        ko "키  {}    1/2 노트 속도    F10/F11 커버    ESC 일시정지",
        en "Keys  {}    1/2 Note Speed    F10/F11 Cover    ESC Pause",
        ja "キー  {}    1/2 ノーツ速度    F10/F11 カバー    ESC 一時停止";
    /// Same, for layouts without cover keys (double play).
    pub HUD_KEYS_NO_COVER =
        ko "키  {}    1/2 노트 속도    ESC 일시정지",
        en "Keys  {}    1/2 Note Speed    ESC Pause",
        ja "キー  {}    1/2 ノーツ速度    ESC 一時停止";
    pub KEYS_CUSTOM =
        ko "사용자 배치",
        en "Custom layout",
        ja "カスタム配置";
    /// Shown from the song start until a second before the first note.
    pub READY =
        ko "READY",
        en "READY",
        ja "READY";
    pub READY_HINT =
        ko "1/2 노트 속도 / F10/F11 레인 커버",
        en "1/2 Note Speed / F10/F11 Lane Cover",
        ja "1/2 ノーツ速度 / F10/F11 レーンカバー";
    /// Readout over the lane after a green number change (`{}` = ms).
    pub READOUT_GREEN =
        ko "{} ms",
        en "{} ms",
        ja "{} ms";
    /// Readout over the lane after a lane cover change (`{}` = percent).
    pub READOUT_COVER =
        ko "커버 {}%",
        en "Cover {}%",
        ja "カバー {}%";
    pub TIMELINE_TITLE =
        ko "판정 타임라인",
        en "Judge Timeline",
        ja "判定タイムライン";
    pub TIMELINE_RANGE =
        ko "최근 8초",
        en "Last 8 seconds",
        ja "直近8秒";
    pub TIMING_FAST =
        ko "FAST",
        en "FAST",
        ja "FAST";
    pub TIMING_SLOW =
        ko "SLOW",
        en "SLOW",
        ja "SLOW";
    /// Label before the pacemaker difference (EX score against the AAA pace).
    pub PACE =
        ko "PACE",
        en "PACE",
        ja "PACE";
    /// The next rank and the EX score still needed for it; `{}` = "AA +123".
    pub NEXT_RANK =
        ko "NEXT {}",
        en "NEXT {}",
        ja "NEXT {}";

    // ---- Result -------------------------------------------------------
    pub RESULT =
        ko "결과",
        en "Result",
        ja "リザルト";
    pub RESULT_SONG_SELECT =
        ko "곡 선택",
        en "Song Select",
        ja "曲選択";
    pub RESULT_RETRY =
        ko "다시 하기",
        en "Retry",
        ja "もう一度";
    pub RESULT_RETRY_OPTIONS =
        ko "옵션 바꿔 다시 하기",
        en "Retry with Options",
        ja "オプションを変えてもう一度";
    pub RESULT_SCREENSHOT =
        ko "스크린샷",
        en "Screenshot",
        ja "スクリーンショット";
    pub SCORE_NOT_SAVED =
        ko "기록이 저장되지 않음",
        en "Score not saved",
        ja "記録は保存されません";
    /// The button of the play options panel opened from the result: play
    /// again with the options as changed (ENTER).
    pub RESULT_OPTIONS_START =
        ko "새 옵션으로 다시 하기",
        en "Retry with New Options",
        ja "新しいオプションでもう一度";
    /// Trend graph: the clear line (`{}` = gauge percent) and the fail line of
    /// the HARD / HAZARD gauges, which fail at 0.
    pub GRAPH_CLEAR_LINE =
        ko "클리어 {}%",
        en "Clear {}%",
        ja "クリア {}%";
    pub GRAPH_FAIL_LINE =
        ko "실패 0%",
        en "Fail 0%",
        ja "失敗 0%";
    /// Marks the point where the stage failed on the trend graph.
    pub GRAPH_FAILED =
        ko "FAILED",
        en "FAILED",
        ja "FAILED";
    /// Tag next to the clear lamp when the lamp got better.
    pub NEW_LAMP =
        ko "램프 갱신",
        en "Lamp Update",
        ja "ランプ更新";
    /// Clear banners. Kept in English next to the clear lamps (FULL COMBO, FAILED).
    pub STAGE_CLEAR =
        ko "STAGE CLEAR",
        en "STAGE CLEAR",
        ja "STAGE CLEAR";
    pub STAGE_FAILED =
        ko "STAGE FAILED",
        en "STAGE FAILED",
        ja "STAGE FAILED";
    pub PERFECT =
        ko "PERFECT",
        en "PERFECT",
        ja "PERFECT";
    pub FULL_COMBO =
        ko "FULL COMBO",
        en "FULL COMBO",
        ja "FULL COMBO";
    pub NEW_RECORD =
        ko "신기록",
        en "New Record",
        ja "新記録";
    /// `{}` is the gauge name; `{}` is the rule note (e.g. "LN").
    pub GAUGE_NAME_RULE =
        ko "{} 게이지 / {}",
        en "{} gauge / {}",
        ja "{}ゲージ / {}";
    /// `{}` is the best EX score.
    pub BEST_EX =
        ko "최고 {}",
        en "Best {}",
        ja "ベスト {}";
    pub FIRST_PLAY =
        ko "첫 플레이",
        en "First play",
        ja "初プレイ";
    pub JUDGE =
        ko "판정",
        en "Judge",
        ja "判定";
    pub TIMING =
        ko "타이밍",
        en "Timing",
        ja "タイミング";
    pub OFFSET =
        ko "오프셋",
        en "Offset",
        ja "オフセット";
    pub MISS_COUNT =
        ko "MISS 수",
        en "MISS count",
        ja "MISS 数";

    // ---- Key config ---------------------------------------------------
    pub KEY_CONFIG =
        ko "키 설정",
        en "Key Config",
        ja "キー設定";
    pub KEY_LANE =
        ko "레인",
        en "Lane",
        ja "レーン";
    pub SET_KEY =
        ko "키 지정",
        en "Set Key",
        ja "キーを設定";
    pub ADD_KEY =
        ko "키 추가",
        en "Add Key",
        ja "キーを追加";
    pub CLEAR_LANE =
        ko "연결 해제",
        en "Unbind",
        ja "割り当て解除";
    pub PRESET =
        ko "프리셋",
        en "Preset",
        ja "プリセット";
    pub SCRATCH =
        ko "스크래치",
        en "Scratch",
        ja "スクラッチ";
    pub FORM_8K =
        ko "8K 형태",
        en "8K Layout",
        ja "8K 配置";
    pub RESET =
        ko "초기화",
        en "Reset",
        ja "リセット";
    pub ANY_KEY =
        ko "아무 키",
        en "Any Key",
        ja "任意のキー";
    pub BIND =
        ko "지정",
        en "Bind",
        ja "割り当て";
    pub SELECTED_LANE =
        ko "선택한 레인",
        en "Selected Lane",
        ja "選択中のレーン";
    pub KEYS_CAPTION =
        ko "키",
        en "Keys",
        ja "キー";
    /// A controller button in a lane's list ("{}" is its number).
    pub PAD_BUTTON =
        ko "패드 {}",
        en "PAD {}",
        ja "パッド {}";
    pub SIDE_LEFT =
        ko "왼쪽",
        en "Left",
        ja "左";
    pub SIDE_RIGHT =
        ko "오른쪽",
        en "Right",
        ja "右";
    pub LAYOUT_TRIGGERS =
        ko "왼쪽, 오른쪽 트리거 사이에 키 6개 (F3: 일자 배치)",
        en "Six keys between the left and right triggers (F3: straight layout)",
        ja "左右のトリガーの間に6つのキー（F3: 一列配置）";
    /// `{}` is the scratch side.
    pub LAYOUT_8K =
        ko "키 8개를 한 줄로, 스크래치는 {} (F2: 교체, F3: 키 6개 + 트리거)",
        en "Eight keys in a row, scratch: {} (F2: swap, F3: six keys and triggers)",
        ja "8つのキーを一列に並べ、スクラッチは{}（F2: 入れ替え、F3: キー6つ + トリガー）";
    pub LAYOUT_STRAIGHT =
        ko "키를 한 줄로 배치",
        en "Keys in a single row",
        ja "キーを一列に配置";
    /// `{}` is the scratch side.
    pub LAYOUT_SCRATCH =
        ko "스크래치는 {} (F2: 교체)",
        en "Scratch: {} (F2: swap)",
        ja "スクラッチは{}（F2: 入れ替え）";
    pub LAYOUT_PER_MODE =
        ko "키 모드마다 배치를 따로 저장",
        en "Each key mode saves its own layout",
        ja "配置はキーモードごとに別々に保存されます";
    pub REBIND_REPLACE =
        ko "이 레인에 쓸 키나 패드 버튼을 누르세요. 레인의 기존 키를 대신하고, 다른 곳에서 쓰던 키는 여기로 옮겨져요.",
        en "Press a key or pad button for this lane. It replaces the lane's current key, and a key used elsewhere moves here.",
        ja "このレーンに使うキーかパッドのボタンを押してください。レーンの既存のキーと置き換わり、他で使っていたキーはここに移ります。";
    pub REBIND_ADD =
        ko "이 레인에 추가할 키나 패드 버튼을 누르세요. 다른 레인이 쓰던 키는 여기로 옮겨져요.",
        en "Press another key or pad button for this lane. A key used by another lane moves here.",
        ja "追加するキーかパッドのボタンを押してください。他のレーンが使っていたキーはここに移ります。";
    pub REBIND_SELECTED =
        ko "Enter로 키를 지정하고, A로 하나 더 추가하며, Backspace로 레인을 비워요.",
        en "Enter binds a key, A adds one more, Backspace clears the lane.",
        ja "Enter でキーを割り当て、A で追加、Backspace でレーンを消去します。";

    // ---- Language setting (Settings screen, first row) ----
    /// Settings page of the language and the program itself.
    pub GROUP_GENERAL =
        ko "일반",
        en "General",
        ja "一般";
    /// Settings page of the song folders and what the song list shows.
    pub GROUP_LIBRARY =
        ko "라이브러리",
        en "Library",
        ja "ライブラリ";
    /// Settings row: the UI language.
    pub ROW_SONG_FOLDERS =
        ko "곡 폴더",
        en "Song Folders",
        ja "曲フォルダ";
    pub HELP_SONG_FOLDERS =
        ko "연결한 BMS 폴더를 보고, 더하고, 끊어요. ENTER로 열어요.",
        en "See, add and unlink the linked BMS folders. ENTER opens the list.",
        ja "追加した BMS フォルダの確認・追加・解除をします。ENTER で開きます。";
    /// `{}` is how many folders are linked.
    pub VALUE_FOLDERS =
        ko "{}개",
        en "{}",
        ja "{}件";
    pub ROW_FILE_ASSOC =
        ko ".bmsp 파일 열기",
        en "Open .bmsp Files",
        ja ".bmsp ファイルを開く";
    pub HELP_FILE_ASSOC =
        ko "켜면 탐색기에서 .bmsp 파일을 두 번 눌렀을 때 이 게임이 열리고 곡을 넣어요.",
        en "When on, double-clicking a .bmsp file in Explorer opens this game and adds the song.",
        ja "オンにすると、エクスプローラーで .bmsp ファイルをダブルクリックしたときにこのゲームが開き、曲を追加します。";
    pub ROW_TOOLS =
        ko "고급 도구",
        en "Advanced Tools",
        ja "詳細ツール";
    pub HELP_TOOLS =
        ko "난이도표, 패키지 만들기, 폴더 복사를 다루는 고급 도구(bpm-gui)를 열어요. ENTER로 열어요.",
        en "Opens the advanced tools (bpm-gui) for tables, making packages and copying folders. ENTER opens it.",
        ja "難易度表、パッケージ作成、フォルダのコピーを扱う詳細ツール（bpm-gui）を開きます。ENTER で開きます。";
    pub VALUE_OPEN =
        ko "열기",
        en "Open",
        ja "開く";
    pub TOAST_TOOLS_OPENED =
        ko "고급 도구에서 바꾼 뒤 이 창으로 돌아오면 목록이 갱신돼요",
        en "Come back to this window after changes in the tools to refresh the list",
        ja "詳細ツールで変更した後このウィンドウに戻ると、一覧が更新されます";
    pub TOAST_TOOLS_MISSING =
        ko "고급 도구(bpm-gui.exe)를 찾지 못했어요",
        en "Could not find the advanced tools (bpm-gui.exe)",
        ja "詳細ツール（bpm-gui.exe）が見つかりませんでした";
    pub ROW_HIDDEN_SONGS =
        ko "숨긴 곡",
        en "Hidden Songs",
        ja "隠した曲";
    pub HELP_HIDDEN_SONGS =
        ko "목록에서 숨긴 곡의 수예요. ENTER로 모두 다시 보여요.",
        en "Songs hidden from the list. ENTER shows them all again.",
        ja "一覧から隠した曲の数です。ENTER ですべて再表示します。";
    pub ROW_LANGUAGE =
        ko "언어",
        en "Language",
        ja "言語";
    /// One sentence under the Language row.
    pub HELP_LANGUAGE =
        ko "메뉴와 글자의 언어를 바꿔요. 바로 적용돼요.",
        en "Changes the language of the menus and text. Applies immediately.",
        ja "メニューと表示の言語を変更します。すぐに反映されます。";
    /// The Korean language's name; shown in Korean whatever the current language is.
    pub LANG_NAME_KO =
        ko "한국어",
        en "한국어",
        ja "한국어";
    /// The English language's name; shown in English whatever the current language is.
    pub LANG_NAME_EN =
        ko "English",
        en "English",
        ja "English";
    /// The Japanese language's name; shown in Japanese whatever the current language is.
    pub LANG_NAME_JA =
        ko "日本語",
        en "日本語",
        ja "日本語";

    // ---- Found after the first capture review ----
    /// Top bar button for Auto Play while it is off.
    pub BUTTON_AUTO =
        ko "자동",
        en "Auto",
        ja "自動";
    /// Hover bubbles of the song select top bar buttons.
    pub TIP_QUIT =
        ko "BEETLE을 종료합니다",
        en "Quit BEETLE",
        ja "BEETLE を終了します";
    pub TIP_SETTINGS =
        ko "소리, 화면, 언어 등 전체 설정",
        en "Audio, display, language and more",
        ja "サウンド・画面・言語などの設定";
    pub TIP_KEY_CONFIG =
        ko "모드별 레인에 키를 지정합니다",
        en "Bind keys to the lanes of each mode",
        ja "モードごとにレーンへキーを割り当て";
    pub TIP_OPTIONS =
        ko "배치, 속도, 판정 등 플레이 옵션",
        en "Note layout, speed, judge and more",
        ja "配置・速度・判定などのプレイオプション";
    pub TIP_AUTO =
        ko "컴퓨터가 대신 플레이합니다",
        en "The computer plays for you",
        ja "コンピューターが代わりにプレイします";
    /// Error toast when the play cannot open an audio device.
    pub TOAST_NO_AUDIO_DEVICE =
        ko "오디오 장치를 찾지 못했어요",
        en "No audio device found",
        ja "オーディオデバイスが見つかりませんでした";
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::{jp_bytes, kr_bytes};
    use fontdue::{Font, FontSettings};

    /// Every Korean character must be in the embedded KR font, or it would be
    /// drawn by the GDI fallback and look different.
    #[test]
    fn every_korean_character_is_in_the_embedded_kr_font() {
        let font = Font::from_bytes(kr_bytes(), FontSettings::default()).expect("KR font");
        let jp = Font::from_bytes(jp_bytes(), FontSettings::default()).expect("JP font");
        let mut missing = Vec::new();
        for (name, texts) in ALL {
            for c in texts[Lang::Ko as usize].chars() {
                if c.is_control() || c == ' ' {
                    continue;
                }
                // A language's own name may be Japanese (see the English test).
                let in_jp = name.starts_with("LANG_NAME_") && jp.lookup_glyph_index(c) != 0;
                if font.lookup_glyph_index(c) == 0 && !in_jp {
                    missing.push(format!("{name}: {c:?} (U+{:04X})", c as u32));
                }
            }
        }
        assert!(
            missing.is_empty(),
            "glyphs missing from the KR font:
{}",
            missing.join(
                "
"
            )
        );
    }

    /// English is Basic Latin and punctuation, which the KR font has. The only
    /// exception is a language's own name (the Settings row shows 日本語 in
    /// every language), which the JP font covers.
    #[test]
    fn english_is_ascii_except_the_language_names() {
        let kr = Font::from_bytes(kr_bytes(), FontSettings::default()).expect("KR font");
        let jp = Font::from_bytes(jp_bytes(), FontSettings::default()).expect("JP font");
        for (name, texts) in ALL {
            let en = texts[Lang::En as usize];
            if en.is_ascii() {
                continue;
            }
            assert!(
                name.starts_with("LANG_NAME_"),
                "{name} has non-ASCII English: {en}"
            );
            for c in en.chars().filter(|c| !c.is_ascii()) {
                assert!(
                    kr.lookup_glyph_index(c) != 0 || jp.lookup_glyph_index(c) != 0,
                    "{name}: {c:?} is in neither embedded font"
                );
            }
        }
    }

    /// Every Japanese character must be in the embedded JP font, or in the KR
    /// font (Latin, punctuation the KR font has). The text engine tries JP
    /// first and then KR for the same characters.
    #[test]
    fn every_japanese_character_is_in_an_embedded_font() {
        let kr = Font::from_bytes(kr_bytes(), FontSettings::default()).expect("KR font");
        let jp = Font::from_bytes(jp_bytes(), FontSettings::default()).expect("JP font");
        let mut missing = Vec::new();
        for (name, texts) in ALL {
            for c in texts[Lang::Ja as usize].chars() {
                if c.is_control() || c == ' ' {
                    continue;
                }
                if jp.lookup_glyph_index(c) == 0 && kr.lookup_glyph_index(c) == 0 {
                    missing.push(format!("{name}: {c:?} (U+{:04X})", c as u32));
                }
            }
        }
        assert!(
            missing.is_empty(),
            "glyphs missing from the JP and KR fonts:
{}",
            missing.join(
                "
"
            )
        );
    }

    #[test]
    fn language_codes_and_cycling() {
        assert_eq!(Lang::from_code("ja"), Some(Lang::Ja));
        assert_eq!(Lang::from_code(" EN "), Some(Lang::En));
        assert_eq!(Lang::from_code("fr"), None);
        for lang in Lang::ALL {
            assert_eq!(Lang::from_code(lang.code()), Some(lang));
        }
        assert_eq!(Lang::Ko.next(), Lang::En);
        assert_eq!(Lang::Ja.next(), Lang::Ko);
        assert_eq!(Lang::Ko.prev(), Lang::Ja);
    }

    #[test]
    fn every_template_has_the_same_placeholders_in_every_language() {
        for (name, texts) in ALL {
            let counts: Vec<usize> = texts.iter().map(|t| t.matches("{}").count()).collect();
            assert!(
                counts.iter().all(|&n| n == counts[0]),
                "{name}: placeholder counts differ {counts:?}"
            );
        }
    }

    #[test]
    fn fill_substitutes_placeholders_in_order() {
        assert_eq!(
            fill("{} 게이지  ·  {}", &["GROOVE", "LN"]),
            "GROOVE 게이지  ·  LN"
        );
        assert_eq!(fill("\"{}\"에 맞는 곡", &["zzz"]), "\"zzz\"에 맞는 곡");
        assert_eq!(fill("no slot", &["x"]), "no slot");
    }
}
