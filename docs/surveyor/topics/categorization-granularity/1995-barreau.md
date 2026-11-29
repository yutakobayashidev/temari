# Finding and Reminding: File Organization from the Desktop

ACM SIGCHI Bulletin, 1995

https://doi.org/10.1145/221296.221307

- Deborah Barreau (College of Library and Information Services, University of Maryland)
- Bonnie A. Nardi (Advanced Technology Group, Apple Computer, Inc.)

## どんなもの？

- 利用者が自分の計算機上のファイルをどう整理し、どう探すかを調べた二つの独立した研究を統合して比較した短報である（SIGCHI Bulletin 27(3), pp. 39–43）。
  - Barreau (1995)：1993 年春、DOS・Windows・OS/2（と Macintosh 1 名）を使う管理職 7 名への面接とディレクトリツアー。
  - Nardi, Anderson & Erickson (1995)：1994 年冬、主に Apple 社員の Macintosh 利用者 15 名への面接（ビデオ撮影）とシステムツアー。
- 両研究で共通した知見は四つある（Abstract）：(1) リマインダー機能があるため場所に基づく探索を好む、(2) 凝った分類体系を避ける、(3) アーカイブする情報は比較的少ない、(4) 情報を ephemeral（短命）、working（作業中）、archived（保管）の 3 種類に分けて扱う。
- 主な違いは、Macintosh 利用者は全員サブディレクトリを使い、DOS 利用者は使っていなかった点である。

## 先行研究と比べてどこがすごいの？

- それまでのオフィスの整理研究は紙の文書が対象だった（Cole, 1982; Malone, 1983; Lansdale, 1988 ほか）。本論文は電子ファイルの整理と探索を扱う（Introduction）。
- 文字ベースの環境で計算機に詳しくない利用者と、GUI 環境で経験豊富な利用者という大きく異なる二集団で、整理行動がよく一致した。著者らはこれを、ファイル名の長さやアイコンといった UI の細部ではなく、情報がどう使われるかに注目した結果だと説明する（Conclusion）。
- 研究者の多くは「アーカイブが利用者の中心的な問題だ」と前提していた（Rao et al., 1994 など）。本論文は、それが研究者自身の必要の反映かもしれないと指摘し、むしろ ephemeral な情報の扱いが手薄だと論じた（Discussion）。

## 技術や手法の"キモ"はどこにある？

- 探索を二つの戦略に分ける（Location-based Search 節）。
  - 場所に基づく探索：ファイルがありそうなディレクトリ・フォルダ・ディスケットに見当をつけて移動し、一覧を日付や名前で並べて目で走査する。見つからなければ繰り返す。
  - 論理的探索：キーワードやファイル名によるテキスト検索（Macintosh の Find、DOS の whereis）。
- Macintosh 利用者の典型的な手順は次のとおり。まず特定の場所を見て、なければ別の場所を見る。数回で見つからなければ Find を使い、それでもだめなら最後の手段として全文検索プログラムを使う。多くの場合は最初に見た場所にファイルがあった。全文検索は遅く、無関係なファイルを大量に返すため、他の手段がすべて失敗したときにしか使われなかった。
- ファイル名は、論理検索で名前を引くためではなく、場所で一覧を走査するときに記憶を呼び起こすために丁寧に付けられていた。ある利用者は当日の朝作ったファイルを探しながら「What did I call that file?」と言い、正確な名前を思い出すより一覧で再認するほうが容易だった。
- 場所はリマインダーにもなる（Reminding 節）。ディレクトリの上位階層に置いて作業を思い出させる、受信箱にメールを残す、デスクトップ右側に翌朝やる書類を置くといった行動が観察された。著者らは、探すこととリマインドすることの「二人の主人」に仕えるには、特定の場所にファイルを結びつける「物理的な」システムのほうが純粋に論理的なシステムより有用だとする。
- 情報の 3 類型（Three Information Types 節）：
  - Ephemeral：寿命が短い（一部のメール、ToDo、メモ、カレンダーなど）。分類せず目に見える場所に置く、トップレベルに緩く置く、デスクトップに置いたままにする、のいずれかで扱われた。
  - Working：寿命が数週間から数か月で頻繁に使う。場所とカテゴリで専用のフォルダに整理され、繰り返し使うので場所を覚えており、見つけるのに困らないと報告された。プロジェクトの終わりに近づきアクセスが減ると、空間的な位置よりカテゴリ構造のほうが整理と探索に重要になる。
  - Archived：寿命が数か月から数年だが、現在の仕事との関係は間接的でめったに使われない。

## どうやって有効だと検証した？

- 二つの質的研究（面接、ディレクトリ／システムツアー、Nardi 側では依頼したファイルを実際に探させる観察）を比較した。統計的な検定は行っていない（File Organization in Electronic Environments 節）。
- 規模の参考値：Nardi 側の利用者の保有量は、最大でファイル 31,000 個・個人ストレージ 1500 MB、最小でファイル 2,400 個・80 MB だった。Barreau 側は OS/2 と Windows の利用者が 1 GB 超、DOS 利用者 3 名はディスクレス端末、1 名は 120 MB の HDD、Macintosh 利用者は 300 MB だった。
- 凝った分類体系の失敗：Macintosh 研究では、アーカイブ情報のために凝った分類体系を作ろうとした試みは、情報の価値に見合わない時間と労力がかかるため失敗したと「全員が」述べた。プロジェクト終了時にアーカイブするファイルを選ぶことが最も難しいとも報告された（Archived information の段落）。
- Barreau 側では、同僚からの返答が遅れて ephemeral のはずの文書が想定より長く残り、ephemeral と working の中間の「no-man's land」で整理を圧迫していた。
- サブディレクトリの使用：Macintosh 研究では全員が使い、混合研究では経験のある 2 名と Macintosh 利用者 1 名だけが使った。著者らは経験の差によるものかもしれないとしつつ、相関の確立には統計的研究が必要だと述べる。

## 議論はあるか？

- 結論で著者らは「利用者は凝った分類体系を、結局十分な価値を生まないので諦める」と述べ、利用者はキーワード体系や入念に設計された論理スキームではなく、仕事の種類と情報の種類に応じて整理するとまとめる（Conclusion）。
- 分類の粒度について数値的な指標（フォルダ数、階層の深さ、フォルダあたりのファイル数）は報告されていない。細かすぎる分類がコストに見合わないという主張は、利用者の自己報告に基づく。
- 標本は小さく（7 名と 15 名）、Nardi 側は主に Apple 社員で、著者ら自身が先進的な利用者集団の可能性を認めている。サブディレクトリ使用の違いも統計的に確かめられていない。
- 情報の使い方（ephemeral／working／archived の比率）を考慮して整理ツールを設計すべきだと提案する。比較的短期の価値を持つアーカイブ情報（数か月前に作った類似文書、会議の締切、URL）は、より良い道具があれば価値が上がる可能性があるが、本研究では検証していない（Discussion）。
- 方法論として、検索だけを切り出して統制する実験は、探索とリマインドが実践の中で結びついているという点を見落とすと批判する（Conclusion）。
- 参考文献リストでは Lansdale の論文が「(1983)」、Nardi らの技術報告が「(1994)」と記載されており、本文中の年（1988、1995）と一致しない。

## 次に読むべき論文はあるか？

1. Barreau, D. K. (1995). [Context as a Factor in Personal Information Management Systems](https://doi.org/10.1002/(SICI)1097-4571(199506)46:5<327::AID-ASI4>3.0.CO;2-C). Journal of the American Society for Information Science.
   - 本論文の一方の元になった管理職 7 名の研究の完全版。文書の取得・整理・維持・検索に影響する要因を扱う。
2. Malone, T. W. (1983). [How Do People Organize Their Desks? Implications for the Design of Office Information Systems](https://doi.org/10.1145/357423.357430). ACM Transactions on Office Information Systems.
   - 紙の机における「files」と「piles」、リマインダー機能を論じた古典で、本論文の場所とリマインドの議論の前提になっている。
3. Cole, I. (1982). [Human Aspects of Office Filing: Implications for the Electronic Office](https://doi.org/10.1177/154193128202600115). Proceedings of the Human Factors Society Annual Meeting.
   - 紙の文書を action information、personal work files、archived information に分類した研究。本論文の ephemeral／working／archived の 3 類型の対応元。
4. Nardi, B., Anderson, K., & Erickson, T. (1994). Filing and Finding Computer Files. Technical Report #118, Apple Computer, Inc.
   - Macintosh 利用者 15 名の研究の元報告（DOI なし）。
