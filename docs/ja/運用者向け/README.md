# Bot運用者向けドキュメント

このフォルダは「Botを動かし続ける（デプロイ/DB/更新/監視/障害対応）」ための資料です。
ITに詳しくない人も読む前提で、用語説明と手順を丁寧に書きます。

## サーバー内の設定をしたい場合

Discordサーバー側の設定（ロール、チャンネル、スプレッドシート）は別冊です。

- [サーバー管理者（ギルドマスター）向け](../サーバー管理者（ギルドマスター）向け/README.md)

## 最初に読む

1. [全体像](01_はじめに.md)
2. [導入](02_導入手順概要.md)
3. [設定（環境変数）](03_導入時の設定詳細.md)
4. [起動と更新（Docker Compose）](10_起動と更新（DockerCompose）.md)
5. [困ったとき](08_トラブルシューティング.md)

## 目次（運用タスク別）

- [監視とログ](07_監視とログ.md)
- [メンテナンス（DB更新/クリーンアップ）](06_メンテナンス（マイグレーションとクリーンアップ）.md)

## PostgreSQL 18 から 19 への更新

`Dockerfile.db` のベースイメージは PostgreSQL 19 です。データが無い新しいボリュームなら、そのまま起動できます。

既に PostgreSQL 18 の名前付きボリューム `pgdata` がある環境では、データが `/var/lib/postgresql/18/docker` に残ります。このボリュームを 19 のコンテナへそのままマウントすると、メジャーバージョンが合わず起動に失敗し、終了コード 1 で止まります。イメージを 19 に替える前に、次のどちらかでデータを移してください。

### 復元で守ること

- **復元が終わるまで bot を起動しない**: 先に起動すると空の DB にマイグレーションが走り、復元してもデータが欠けます。`./mng.sh prod up` は bot も起動するので、移行中は使いません。
- **DB の初期化が終わってから復元する**: 初期化には 30 秒の待機が含まれ、最後に DB が再起動します。途中で始めた復元は切断されることがあります。`pg_isready` は初期化中でも成功するため、ログの `init process complete` で判断します。
- **件数を比べて確認する**: psql はエラーがあっても終了コード 0 を返します。

### ダンプして復元する（本番の Docker Compose）

19 の DB イメージを GHCR に公開した後、`docker-compose.yml` のあるディレクトリで bash から実行します。`.env.db` の `DB_NAME` は `gbf_bot_db` の前提です。手順 3 が終わるまで `docker compose pull` はしないでください。

1. bot を止め、18 のデータを退避します。`dump complete` が表示されなければ中止してください。

    ```bash
    docker compose stop app maintenance_scheduler
    # 切り戻し用に 18 のイメージを別名で残す
    docker tag ghcr.io/varubogu/gbf_discord_bot_rs-db:latest gbf-db:pg18-backup
    docker compose exec -T db pg_dumpall -U postgres > pg18.sql
    tail -n 5 pg18.sql | grep 'dump complete'
    ```

2. 移行前の件数を記録します。

    ```bash
    cat > counts.sql <<'SQL'
    SELECT table_schema||'.'||table_name,
      (xpath('/row/c/text()', query_to_xml(format('SELECT count(*) AS c FROM %I.%I', table_schema, table_name), false, true, '')))[1]
    FROM information_schema.tables
    WHERE table_type='BASE TABLE' AND table_schema IN ('public','master','guild_master','worker')
    ORDER BY 1;
    SQL
    docker compose exec -T db psql -U postgres -d gbf_bot_db -At < counts.sql > before.txt
    ```

3. ボリュームを複製してから削除します。`VOL` には `docker volume ls` に出る実際の名前を入れ、複製の成功を確かめてから `docker volume rm` に進んでください。

    ```bash
    VOL=プロジェクト名_pgdata
    docker compose stop db
    docker volume create pgdata_pg18_backup
    docker run --rm -v $VOL:/from:ro -v pgdata_pg18_backup:/to postgres:18 cp -a /from/. /to/

    docker compose rm -sf db
    docker volume rm $VOL
    ```

4. 19 の DB だけを起動し、初期化の完了を待ちます。

    ```bash
    docker compose pull db
    docker compose up -d db
    timeout 120 sh -c "until docker compose logs db 2>&1 | grep -q 'init process complete'; do sleep 2; done"
    sleep 3
    ```

5. 復元して件数を比べます。

    ```bash
    docker compose exec -T db psql -U postgres < pg18.sql > restore.log 2> restore.err
    grep ERROR restore.err
    docker compose exec -T db psql -U postgres -d gbf_bot_db -At < counts.sql > after.txt
    diff before.txt after.txt && echo 件数一致
    docker compose exec -T db psql -U postgres -d gbf_bot_db -c 'ANALYZE'
    ```

    `already exists` のエラーが、ロール 6 件とデータベース 1 件の計 7 件だけなら正常です。初期化が先に同じものを作るためです。ほかのエラーが出たり件数が違ったりした場合は、bot を起動せずに切り戻してください。

6. `./mng.sh prod up` で bot を起動します。

`pg18.sql` にはロールのパスワードハッシュも含まれます。リポジトリにコミットせず、不要になったら削除してください。

### ダンプして復元する（開発用コンテナ `dev-db`）

```bash
docker exec dev-db pg_dumpall -U postgres > pg18.sql
tail -n 5 pg18.sql | grep 'dump complete'   # 表示されなければ中止する
docker rm -f dev-db
docker volume rm pgdata
./mng.sh dev up
# mng.sh は初期化の完了前に戻るため、ログで完了を待つ
timeout 120 sh -c "until docker logs dev-db 2>&1 | grep -q 'init process complete'; do sleep 2; done"
sleep 3
docker exec -i dev-db psql -U postgres < pg18.sql
```

### 切り戻し

手順 1 のイメージと手順 3 の複製があれば 18 に戻せます。19 に切り替えた後に書き込まれたデータは戻りません。

```bash
docker compose down
docker volume rm $VOL
docker volume create $VOL
docker run --rm -v pgdata_pg18_backup:/from:ro -v $VOL:/to postgres:18 cp -a /from/. /to/
docker tag gbf-db:pg18-backup ghcr.io/varubogu/gbf_discord_bot_rs-db:latest
./mng.sh prod up
```

### pg_upgrade で変換する

18 と 19 の両方のバイナリを持つイメージが必要なため、通常はダンプして復元する方が簡単です。次の内容を `pgup` という名前でビルドします。

```dockerfile
FROM postgres:18 AS old
FROM postgres:19
COPY --from=old /usr/lib/postgresql/18 /usr/lib/postgresql/18
COPY --from=old /usr/share/postgresql/18 /usr/share/postgresql/18
```

bot と DB を止め、上の手順 3 と同じ方法でボリュームを複製します（元のボリュームは削除しません）。次の内容を `up.sh` に保存します。最後の `pg_hba.conf` のコピーを省くと、bot から DB に接続できません。

```bash
set -e
O=/var/lib/postgresql/18/docker; N=/var/lib/postgresql/19/docker
mkdir -p -m 700 $N; cd /tmp
/usr/lib/postgresql/19/bin/initdb -D $N -U postgres
/usr/lib/postgresql/19/bin/pg_upgrade -b /usr/lib/postgresql/18/bin -B /usr/lib/postgresql/19/bin -d $O -D $N -U postgres
cp $O/pg_hba.conf $N/pg_hba.conf
```

変換してから、19 のイメージで起動します。

```bash
docker run --rm -u postgres -v $VOL:/var/lib/postgresql -v $PWD/up.sh:/up.sh:ro --entrypoint bash pgup /up.sh
```
