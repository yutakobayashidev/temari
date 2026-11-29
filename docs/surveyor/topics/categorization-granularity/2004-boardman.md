# "Stuff goes into the computer and doesn't come out": A Cross-tool Study of Personal Information Management

Proceedings of the SIGCHI Conference on Human Factors in Computing Systems (CHI '04), 2004

https://doi.org/10.1145/985692.985766

- Richard Boardman (Department of Electrical and Electronic Engineering, Imperial College London)
- M. Angela Sasse (Department of Computer Science, University College London)

頁番号は著者版 PDF（全 8 頁）の頁を示す。論文集では pp.583–590 に当たる。

## どんなもの？

- ファイル、電子メール、Web ブックマークの 3 種類のコレクションを同じ参加者で横断的に調べた、個人情報管理（PIM）の実証研究である（p.1–2）。
- Phase 1 では 31 人にデスクトップツアー形式の半構造化インタビューを行い、各コレクションのフォルダ構造のスクリーンショットを取った（p.2）。
- Phase 2 では 8 人について平均 286 日（最短 218、最長 309）にわたりフォルダ構造のスナップショット（フォルダごとの項目数を含む）と日誌を集め、整理戦略の時間変化を追った（p.2）。
- 既存の分類（frequent filer / spring cleaner / no-filer など）では参加者を説明しきれず、ファイル（F1–F3）、メール（E1–E4）、ブックマーク（B1–B3）の新しい戦略分類と、ツール横断のプロファイル（CT1–CT4）を提案した（p.3–5）。

## 先行研究と比べてどこがすごいの？

- 先行研究はメール、ブックマーク、ファイルを個別に扱っていた。本研究は同一人物の 3 ツールを比較し、整理戦略がツールごとに大きく異なることを示した（p.2, p.7）。
- 先行研究の多くは一時点のスナップショットだった。本研究は約 9 か月の縦断データで、整理戦略の変化が緩やかで微調整にとどまることを示した（p.6–8）。
- ファイル整理戦略の分類は先行研究になく、本研究が参加者の説明から一から作った（p.3）。

## 技術や手法の"キモ"はどこにある？

- 参加者に事前の片付けを禁じた上で、各自の主要なファイルコレクション（My Documents、UNIX のホームディレクトリなど）をツアーしてもらった（p.2）。
- フォルダ構造を、フォルダ名の概念の種類（project、document class、role、contact、topic/interest など）と、ツール間で重複するフォルダの数という 2 つの観点で分析した（p.2, p.4–5）。
- 各ツールの戦略を「pro-organizing（整理努力が大きい）」と「organizing-neutral（整理努力が小さい）」に二分し、3 ツールの組み合わせでプロファイルをクラスタ化した（p.5, Table 5–6）。

## どうやって有効だと検証した？

- 整理の程度（Phase 1, n = 31、Table 1, p.3）：
  - フォルダ数の平均はファイル 56.6（最小 5、最大 218）、メール 32.3（0〜181）、ブックマーク 16.8（0〜180）。
  - フォルダの平均の深さはファイル 3.3、メール 1.7、ブックマーク 1.3。
  - 未整理項目（ルートフォルダかデスクトップにある項目）の平均はファイル 66、メール 828（受信箱のサイズ）、ブックマーク 44。コレクションに占める未整理の割合（Phase 2 の n = 8）はファイル 3%、メール 41.6%、ブックマーク 38.8%。
- ファイル整理戦略（Table 2, p.3）：
  - F1（作成時にほぼすべてを整理）18 人、フォルダ数平均 61.0、未整理平均 14.1。
  - F2（大半を整理するが作業中の多くを未整理で置く）11 人、フォルダ数平均 58.8、未整理平均 117.5。
  - F3（ときどき整理、フォルダが少ない）2 人、フォルダ数平均 5.0、未整理平均 240.0。
- メール整理戦略（Table 3, p.4）：E1（frequent filer）8 人はフォルダ平均 50.4・受信箱平均 25.1、E2 は 14 人で 39.9・1001.6、E3（1 日 5 通未満しか整理しない）7 人は 5.9・1367.9、E4（no-filer）2 人は 0・1105.5。21 人は 75 通超の受信箱（平均 1137）を持ち、複数の戦略を併用していた（p.4）。
- ブックマーク整理戦略（Table 4, p.4）：B1 8 人はフォルダ平均 46.4、B2 12 人は 9.6、B3（no-filer）10 人は 3.4。
- フォルダ名の概念（p.4）：ファイルは project 34%、document class 17%、role 9%。メールは role 22%、project 20%、contact 18%、topic/interest 11%、mailing list 11%。ブックマークは topic/interest 61%、document class 10%、project 6%、contact 6%。
- ツール間のフォルダ重複（p.5）：ファイルとメールの重複は平均 7.0 フォルダ（SD 5.6, n = 28）、ファイルとブックマークは 2.9（SD 1.9, n = 23）、メールとブックマークは 2.8（SD 3.1, n = 23）。重複フォルダの多くは project（40%）か role（27%）だった。
- 検索より閲覧（browsing）が 3 ツールすべてで強く好まれ、検索は最後の手段と見なされていた。ファイルではフォルダまで辿ってから中の項目を並べ替える併用が多かった（p.5）。見つからない原因として挙げられたのは、削除・アーカイブ、散らかり（clutter）、誤った場所への整理（misfiling）の 3 つだった（p.5）。
- プロファイル（Table 6, p.5）：CT1（3 ツールとも pro-organizing）8 人（26%）、CT2（ファイルとメールのみ）14 人（45%）、CT3（ファイルのみ）7 人（23%）、CT4（全ツールで organizing-neutral）2 人（6%）。
- 縦断データ（Table 7, p.6）：1 日あたりのフォルダ作成数の平均はファイル 0.35、メール（アーカイブしない 4 人）0.06、ブックマーク 0.03。1 日あたりの項目追加数はファイル 5.92、メール 5.28、ブックマーク 0.20。Phase 2 期間中のファイルのフォルダ数増加は平均 100（98.6%）、項目数増加は平均 1764（164.6%）。

## 議論はあるか？

- 粒度に関係する声として、過去にメールのフォルダを細かく分けすぎて維持できず、階層を平らにした参加者がいる。「I used to have lots of folders for each sub-project but there wasn't enough time to manage them. Ideally there'd be rich structure but the hierarchy is now flattened」（P12, p.6）。ブックマークでも、報告された 6 件の変化のうち 5 件が整理を減らす方向（全フォルダの放棄など）だった（p.6）。ファイルについて報告された過去の変化 5 件は、すべて整理を増やす方向だった（p.6）。
- 逆に、トップレベルのプロジェクトフォルダが増えすぎたため、完了したプロジェクトを「old」フォルダの下にまとめ直した参加者もいる（P28: 「in the top level I have all the projects I have done in my PhD and they have become too many」, p.7）。
- 再編成の手間は変更の障壁になる。「Although the system I use at the moment is broken, I know how it works. To take on board a new system, I'd basically have to deal with 2 systems for a while」（P31, p.6）。P28 も以前から再編成を計画していたが、労力のために先延ばしにしていた（p.7）。
- 著者らは、整理戦略の違いを情報への価値づけ（自分で作ったファイルは所有感が強く整理する価値があると感じる）、検索のされ方（メールは送信者や日付でソートされるのでフォルダ整理の必要が小さい）、取得のされ方（メールは制御できない形で流入する）、性格で説明する（p.7）。
- 設計上の含意として、整理したい人には整理できるようにしつつ、整理したくない人を罰しない柔軟さを求める（p.7）。また、フォルダ階層は変化が遅いことで環境への親しみを生み、ユーザーが好む場所ベースの探索を支えるとして、persistence（構造の永続性）を見落とされがちな設計目標に挙げる（p.8）。
- 研究参加自体が「自己監査」効果を生み、12 人がインタビュー中に場当たり的な片付けをし、Phase 2 で戦略を変えた 2 人も研究への参加による内省を主な理由に挙げた（p.6–7）。観察が行動を変えた可能性がある。
- 参加者 31 人の大半が著者らの大学から集めた研究者・学生であり、Phase 2 は 8 人で、メールのデータは技術的問題で 6 人分しか取れなかった（p.3, p.6）。
- 要約者の注記：本論文はフォルダ数や深さの記述統計と質的証言を与えるが、フォルダの細かさと検索性能の因果関係は測っていない。

## 次に読むべき論文はあるか？

1. Whittaker, S. & Sidner, C. (1996). [Email overload: exploring personal information management of email](https://doi.org/10.1145/238386.238530). Proceedings of CHI '96.
   - frequent filer / spring cleaner / no-filer の分類を提示した、メール整理研究の基準点。
2. Malone, T. W. (1983). [How do people organize their desks? Implications for the design of office information systems](https://doi.org/10.1145/357423.357430). ACM Transactions on Office Information Systems.
   - filing と piling という 2 つの基本戦略を見出し、分類の困難さを論じた PIM 研究の原点。
3. Barreau, D. & Nardi, B. A. (1995). [Finding and reminding: file organization from the desktop](https://doi.org/10.1145/221296.221307). ACM SIGCHI Bulletin.
   - 情報を ephemeral / working / archived に分け、場所ベースの閲覧が検索より好まれることを示した。
4. Abrams, D. _et al._ (1998). [Information archiving with bookmarks: personal Web space construction and organization](https://doi.org/10.1145/274644.274651). Proceedings of CHI '98.
   - ブックマークの整理戦略を 4 分類した研究で、本論文がブックマーク分類の比較対象にした。
