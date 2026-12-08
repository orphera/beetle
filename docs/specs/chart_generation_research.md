# 채보 생성·편곡 관련 연구 정리

2026-12-09에 조사한 내용. 편곡(`chart-arrange`, B39–B55)과 DJMAX 영상 채보 추출에 참고할 논문과 도구를 모았다.
수치는 각 논문이 보고한 값이고, 직접 재현하지 않았다.

## 요약

- 영상에서 채보를 옮기는 공개 도구는 없다. 직접 만든다.
- 조사한 논문 중 사람이 직접 쳐 보는 평가(재미, 플레이 감각)를 한 것은 하나도 없다. 모두 사람 채보와 얼마나 비슷한지만 잰다.
- 6~8레인 키보드 채보(BMS, IIDX, DJMAX)의 레인 배치를 다룬 연구는 없다. 가장 가까운 것은 osu!mania 4K다.
- Beetle에 바로 쓸 만한 것은 셋이다.
  1. TCP: 사람 채보 구간을 검색해 레인을 복사하는 방식
  2. GenerationMania: 악기 종류별로 "직전 몇 마디 동안 플레이 노트였던 비율"을 특징으로 쓰는 방식
  3. ChartGenEval: 일부러 망가뜨린 채보로 지표를 검증하는 방식

## 1. Time-based Chart Partitioning (TCP)

Hanzen, Halina, Guzdial. AIIDE 2025. osu!mania 4K. 코드는 공개되지 않았다.

**방식**

1. 노트 시각: 신경망(AutoOsu의 onset head)으로 찾은 뒤 마디 안 가장 가까운 분할(2·3·4·6·8·12·16·24·32분할)에 맞춘다.
2. 레인: 학습하지 않고 사람 채보에서 복사한다.
   - 채보를 무작위 지점에서 둘로 계속 나눠 0.25마디 이하 구간으로 쪼갠다.
   - 구간마다 사람 채보 1,077개 전체를 창으로 훑어, 노트의 (마디 안 위치, 분할)이 **완전히 같은** 곳을 찾는다.
   - 찾으면 그중 하나를 무작위로 골라 레인을 복사한다. 리듬은 그대로 둔다.
   - 못 찾으면 더 잘게 나눠 다시 찾고, 노트 하나까지 내려가면 아무 단일 노트나 쓴다.

**결과** (테스트 100채보, AutoOsu와 비교)

| 지표 | TCP | AutoOsu (허용 오차 0.005마디) |
|---|---|---|
| 노트 시각 F1 | 0.765 | 0.742 (오차 0.001마디에서는 0.208) |
| 시각+레인 F1 | 0.134 | 0.136 |
| 국소 패턴 재현율 0.25마디 | 0.829 | 0.809 |
| 국소 패턴 재현율 1마디 | 0.313 | 0.256 |
| 국소 패턴 재현율 2마디 | 0.093 | 0.069 |

짧은 레인 배열(2~4노트)은 사람과 더 비슷하고, 5노트 이상은 AutoOsu가 약간 낫다.

**한계**: 국소 패턴만 다뤄 곡 전체의 반복 모티프를 재현하지 못한다. 사람이 직접 쳐 보는 평가가 없다. 4K에서만 시험했다.

**Beetle 쪽 의미**

- B47 "패턴" 프리셋(`pattern.rs`, 반 마디 청크)과 같은 계열이다. ez2pattern 페이지(778개)를 그대로 패턴 데이터베이스로 쓸 수 있다.
- TCP에 없는 곡 전체 반복은 "앞에 나온 소리는 같은 레인" 규칙이 채운다.
- 키보드 채보 편곡은 원본 레인(`origin`)의 움직임을 따라야 하므로(B40), 검색 조건에 리듬과 함께 원본 움직임 모양을 넣어야 한다.

## 2. GenerationMania

Lin, Xiao, Riedl. AIIDE 2019. [arXiv 1806.11170](https://arxiv.org/abs/1806.11170).
코드와 데이터는 [xxbidiao/GenerationMania](https://github.com/xxbidiao/GenerationMania)에 있지만 **라이선스가 없다**. 코드를 쓰려면 저자 허락이 필요하고, 아이디어만 빌린다.

**문제**: beatmania IIDX의 키음 이벤트마다 "플레이어가 치는 노트인지, 배경 자동 재생인지"를 고른다. 레인 배치는 겹치지 않게 옮기는 규칙뿐이고 평가하지 않는다.

**데이터 (BOF2011)**: BMS of Fighters 2011 366곡, 1,454채보. 키음 이벤트 432만 개 중 28.7%가 플레이 노트.

**특징**

1. 악기 종류: 샘플의 MFCC를 작은 CNN으로 27종 분류(정확도 84%). 학습 정답은 샘플 파일 이름의 키워드(kick, snare 등)로 만든다.
2. 박 위치: 한 박을 16칸으로 나눈 위치.
3. 난이도 부하: osu!mania식 규칙으로 400 ms 구간 부담을 계산.
4. **관계 요약**: 직전 2·4·8·16·32박 구간마다, 악기 종류별로 플레이 노트였던 비율(5×27×2).

**결과** (F1, 테스트 145채보)

| 모델 | F1 |
|---|---|
| 무작위 | 0.29 |
| 전부 플레이 | 0.47 |
| LSTM | 0.42 |
| LSTM + 관계 요약 | 0.56 |
| 순방향 신경망 + 관계 요약 + 난이도 부하 | **0.70** |

- 관계 요약이 모든 모델에서 효과가 가장 컸다. 저자는 이것을 "채보 작가의 스타일"이라 부른다.
- 효과 없던 것: 노트 밀도, 음높이, 악기 종류 수 변경, 마디 계층, 다층 LSTM.
- 생성할 때 다른 채보의 관계 요약을 넣어 그 작가 스타일로 만들 수 있다.
- 쉬운 채보일수록 결과 편차가 크다.

**Beetle 쪽 의미**

- 8K 트리거 자격(B43 `trig_ok`)과 4K·6K 키음 편곡(B41)에 "직전 몇 마디 동안 이 악기가 플레이 노트였던 비율"을 특징으로 더할 수 있다. DJMAX 트리거가 마디·프레이즈 단위로 같은 소리 흐름을 유지한다는 관찰과 같은 결론이다.
- `sound.rs`는 크기·밝기·저음·길이만 잰다. 파일 이름 키워드로 정답을 만들어 악기 분류기를 학습할 수 있다.
- 키음 선택은 GenerationMania, 레인 배치는 TCP 방식으로 나누면 서로 빈 곳을 채운다.

## 3. ChartGenEval

Lin (NYCU). 2026-07. [arXiv 2607.12857](https://arxiv.org/abs/2607.12857). Taiko 채보.
코드는 [JacobLinCool/ChartGenEval](https://github.com/JacobLinCool/ChartGenEval)에 있다고 하나(확인 안 함) 라이선스는 확인하지 못했다.

**방식**: 지표마다 일부러 망가뜨린 채보(9종: 타이밍 흔들기, 전체 밀기, 노트 종류 섞기, 루프 반복, 흔한 패턴으로 바꿔 쓰기, 밀도 배율, 폭주 삽입, 마디 순서 섞기 등)를 넣어, 그 지표가 망가진 정도에 맞게 나빠지는지 확인한다.

**핵심 지표**: 모두 같은 난이도 사람 채보의 10~90 백분위 범위와 비교한다.

- 전이 익숙함: 사람 채보에 없던 (간격, 종류) 3-gram 비율 r → exp(−r/0.08)
- 4-gram 반복률
- 순간 밀도 급증: 95 백분위 밀도 증가가 사람 한도를 넘는 정도
- 노트 밀도

**중요한 발견**: 흔한 패턴으로 바꿔 쓰면 perplexity가 37% *좋아지고*, 루프로 무너뜨리면 self-similarity가 62% 오른다. 흔히 쓰는 지표가 나쁜 채보에 좋은 점수를 준다. 이전에 편곡이 "통계는 맞는데 재미없다"는 결론에 이른 것과 같은 현상이다.

저자도 이 지표가 품질 순위가 아니라 특정 실패의 검사일 뿐이라고 밝힌다. 재미는 재지 않는다.

**Beetle 쪽 의미**: `examples/pattern_eval.rs`의 지표에도 같은 검증을 적용할 수 있다. 일부러 망가뜨린 편곡(루프 반복, 무작위 레인, 흔한 패턴 반복)에 지표가 나빠지는지 먼저 확인한다.

## 4. 그 밖의 논문

| 논문 | 대상 | 요점 | 코드 |
|---|---|---|---|
| Transfer Learning for Rhythm Game Chart Generation ([2610.14955](https://arxiv.org/abs/2610.14955), 서강대·CMU, 2026-10) | osu! 3모드, Clone Hero | 고정된 음악 전사 인코더 + Transformer 디코더로 (시각 10 ms, 레인, 종류) 토큰 생성. mania 노트+종류 F1 0.506, 사람끼리 비교 0.45~0.58. 5초 구간 독립 생성이라 반복 구조 없음 | 없음 |
| ITGPT ([2607.14148](https://arxiv.org/abs/2607.14148), 2026-07) | DDR/ITG | 시각(박·마디·4마디·8마디 계층 Transformer) → 화살표(직전 500스텝). 시각 F1 0.78, 화살표 정확도 0.59, 상위 3개 0.90. 4~8 n-gram 반복 벌점, 다음 3스텝 함께 예측, 좌우 반전 증강 | [miguelomalley/ITGPT](https://github.com/miguelomalley/ITGPT) (라이선스 미표기) |
| STRUM ([2605.12135](https://arxiv.org/abs/2605.12135), 2026-05) | Clone Hero | 음원 분리(htdemucs) 후 악기별 전사. 드럼 F1 0.84. 기타·베이스 레인은 규칙 기반이고 정확도 약 0.20, "사람 레인 패턴을 재현하지 못한다"고 인정 | [opria123/strum](https://github.com/opria123/strum) (MIT라고 명시) |
| GenéLive! ([2202.12823](https://arxiv.org/abs/2202.12823), KLab, AAAI 2023) | 러브라이브! 스쿠스타 | 실제 서비스에 쓰인 생성기(제작 비용 최대 절반 감소). DDC식 CNN+BiLSTM 노트 시각 모델에 박 가이드(마디 첫 박 2, 나머지 박 1, 그 밖 0)를 넣어 F1 0.76→0.80. 레인 배치는 다루지 않음. 사람이 다듬는 초안용 | [KLab/AAAI-23](https://github.com/KLab/AAAI-23) |
| Beat-Aligned Spectrogram-to-Sequence (GOCT, [2311.13687](https://arxiv.org/abs/2311.13687), ISMIR 2023 LBD) | osu!mania 4K | 4박 창에 맞춰 늘이고 줄인 입력으로 Transformer가 (시각, 레인) 토큰 생성. 6,781채보. **박 정렬 여부가 결정적**: 8분음표 F1 87.9% vs 70.0%, 12분음표 59.2% vs 9.2%. ms 단위 입력으로는 셋잇단 같은 박 구조를 거의 못 배운다 | [stet-stet.github.io/goct](https://stet-stet.github.io/goct) (확인 안 함) |
| TaikoNation ([2107.12506](https://arxiv.org/abs/2107.12506), FDG 2021) | Taiko | LSTM이 다음 4시점을 한꺼번에 예측. 지표는 8칸 이진 패턴의 다양성과 사람 패턴 교집합(94%, DDC 83%). 레인 없음 | [emily-halina/TaikoNationV1](https://github.com/emily-halina/TaikoNationV1) |

## 5. 도구와 데이터

- [Mapperatorinator](https://github.com/OliBomby/Mapperatorinator): osu! 전 모드 생성기. 가장 활발하다.
- [rhythm-chart-diffusion](https://github.com/qxxiit/rhythm-chart-diffusion): POSTECH, 이산 확산 생성기. 개발 중.
- [pjsekai notes](https://universe.roboflow.com/mikuverse/pjsekai-notes): 프로세카 노트 인식 데이터셋(120장, 7종). DJMAX 영상 추출에는 쓰지 않는다. 화면이 고정되어 있어 레인별 밝기 변화로 충분하다.
- 형식 변환: [om2bms](https://github.com/ThorsThunder04/om2bms), [osu2bms](https://github.com/MsrLab-org/osu2bms), [bmtranslator](https://github.com/vysiondev/bmtranslator), [rgchart](https://docs.rs/crate/rgchart) (Rust, mania 형식들).

## 6. 다음에 해 볼 만한 것

1. ez2pattern 채보로 TCP식 구간 검색 편곡을 만들어 B47 "패턴" 프리셋과 비교한다.
2. 트리거·키음 선택에 GenerationMania식 관계 요약 특징을 더한다.
3. `pattern_eval.rs` 지표를 망가뜨린 편곡으로 검증한다.
4. 신경망 편곡(`nn.rs`)의 입력이 ms 단위인지 박 위치인지 확인한다. GOCT 결과로 보면 박 위치(마디 안 위치, 분할)로 넣어야 셋잇단 같은 구조를 배운다. TCP의 검색도 같은 표현을 쓴다.
