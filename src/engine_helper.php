<?php
error_reporting(E_ALL);
$pg = getenv('DB_CONNECTION') === 'pgsql';
$connections = [];

function quote(string $name): string
{
    global $pg;
    return $pg ? '"'.str_replace('"', '""', $name).'"' : '`'.str_replace('`', '``', $name).'`';
}

function connect(?string $database): PDO
{
    global $pg, $connections;
    $key = $database ?? '';
    if (isset($connections[$key])) {
        return $connections[$key];
    }
    $host = getenv('DB_HOST');
    $port = getenv('DB_PORT');
    $dsn = $pg
        ? "pgsql:host=$host;port=$port;dbname=".($database ?? 'postgres')
        : "mysql:host=$host;port=$port;charset=utf8mb4".($database === null ? '' : ";dbname=$database");
    return $connections[$key] = new PDO($dsn, getenv('DB_USERNAME') ?: null, getenv('DB_PASSWORD') ?: null, [
        PDO::ATTR_ERRMODE => PDO::ERRMODE_EXCEPTION,
        PDO::ATTR_DEFAULT_FETCH_MODE => PDO::FETCH_ASSOC,
    ]);
}

function disconnect(string $database): void
{
    global $connections;
    unset($connections[$database]);
}

function exists(string $database): bool
{
    global $pg;
    $sql = $pg ? 'SELECT 1 FROM pg_database WHERE datname = ?' : 'SELECT 1 FROM information_schema.schemata WHERE schema_name = ?';
    $statement = connect(null)->prepare($sql);
    $statement->execute([$database]);
    return $statement->fetchColumn() !== false;
}

function tables(string $database): array
{
    global $pg;
    $sql = $pg
        ? "SELECT tablename FROM pg_tables WHERE schemaname = 'public' ORDER BY tablename"
        : "SELECT table_name FROM information_schema.tables WHERE table_schema = DATABASE() AND table_type = 'BASE TABLE' ORDER BY table_name";
    return connect($database)->query($sql)->fetchAll(PDO::FETCH_COLUMN);
}

function columns(string $database, string $table): array
{
    global $pg;
    $sql = $pg
        ? "SELECT column_name FROM information_schema.columns WHERE table_schema = 'public' AND table_name = ? ORDER BY ordinal_position"
        : 'SELECT column_name FROM information_schema.columns WHERE table_schema = DATABASE() AND table_name = ? ORDER BY ordinal_position';
    $statement = connect($database)->prepare($sql);
    $statement->execute([$table]);
    return $statement->fetchAll(PDO::FETCH_COLUMN);
}

function drop_database(string $database): void
{
    global $pg;
    disconnect($database);
    connect(null)->exec('DROP DATABASE IF EXISTS '.quote($database).($pg ? ' WITH (FORCE)' : ''));
}

function create(string $database): void
{
    drop_database($database);
    connect(null)->exec('CREATE DATABASE '.quote($database));
}

function value($value)
{
    if (is_resource($value)) {
        $value = stream_get_contents($value);
    }
    if (is_string($value) && !mb_check_encoding($value, 'UTF-8')) {
        return '<'.strlen($value).' bytes>';
    }
    return $value;
}

function snapshot(string $database, array $ignored): array
{
    $out = [];
    $pdo = connect($database);
    foreach (tables($database) as $table) {
        if (in_array($table, $ignored, true)) {
            continue;
        }
        $columns = columns($database, $table);
        $keyed = in_array('id', $columns, true);
        $order = $keyed ? ' ORDER BY '.quote('id') : '';
        $rows = [];
        $index = 0;
        foreach ($pdo->query('SELECT * FROM '.quote($table).$order) as $row) {
            $index++;
            $key = $keyed && is_numeric($row['id']) ? (int) $row['id'] : $index;
            $rows[] = [$key, array_map('value', $row)];
        }
        $out[$table] = $rows;
    }
    return $out;
}

function copy_mysql(string $from, string $to): void
{
    $source = tables($from);
    if (!exists($to) || shape($to) !== shape($from)) {
        create($to);
        $target = connect($to);
        $target->exec('SET FOREIGN_KEY_CHECKS = 0');
        foreach ($source as $table) {
            $create = connect($from)->query('SHOW CREATE TABLE '.quote($table))->fetch(PDO::FETCH_NUM)[1];
            $target->exec($create);
        }
    }
    $target = connect($to);
    $target->exec('SET FOREIGN_KEY_CHECKS = 0');
    $from_state = table_state($from, $source);
    $to_state = table_state($to, $source);
    foreach ($source as $table) {
        if ($from_state[$table][0] !== $to_state[$table][0]) {
            $target->exec('DELETE FROM '.quote($table));
            $target->exec('INSERT INTO '.quote($table).' SELECT * FROM '.quote($from).'.'.quote($table));
        }
        if ($from_state[$table][1] !== null && $from_state[$table][1] !== table_state($to, [$table])[$table][1]) {
            $target->exec('ALTER TABLE '.quote($table).' AUTO_INCREMENT = '.(int) $from_state[$table][1]);
        }
    }
    $target->exec('SET FOREIGN_KEY_CHECKS = 1');
}

function shape(string $database): array
{
    global $pg;
    $schema = $pg ? "'public'" : 'DATABASE()';
    $type = $pg ? 'data_type' : 'column_type';
    return connect($database)->query("SELECT table_name, column_name, $type FROM information_schema.columns WHERE table_schema = $schema ORDER BY table_name, ordinal_position")->fetchAll(PDO::FETCH_NUM);
}

function table_state(string $database, array $tables): array
{
    $pdo = connect($database);
    try {
        $pdo->exec('SET SESSION information_schema_stats_expiry = 0');
    } catch (PDOException) {
    }
    $state = [];
    foreach ($pdo->query('CHECKSUM TABLE '.implode(', ', array_map('quote', $tables)))->fetchAll(PDO::FETCH_NUM) as [$name, $checksum]) {
        $state[substr($name, strpos($name, '.') + 1)] = [$checksum, null];
    }
    $statement = $pdo->prepare('SELECT table_name, auto_increment FROM information_schema.tables WHERE table_schema = DATABASE()');
    $statement->execute();
    foreach ($statement->fetchAll(PDO::FETCH_NUM) as [$name, $next]) {
        if (isset($state[$name])) {
            $state[$name][1] = $next;
        }
    }
    return $state;
}

function copy_pgsql(string $from, string $to): void
{
    $source = tables($from);
    if (!exists($to) || shape($to) !== shape($from)) {
        drop_database($to);
        disconnect($from);
        connect(null)->exec('CREATE DATABASE '.quote($to).' TEMPLATE '.quote($from));
        return;
    }
    $target = connect($to);
    $target->beginTransaction();
    $target->exec('SET LOCAL session_replication_role = replica');
    $target->exec('TRUNCATE '.implode(', ', array_map('quote', $source)));
    foreach ($source as $table) {
        $columns = columns($from, $table);
        $insert = $target->prepare('INSERT INTO '.quote($table).' ('.implode(', ', array_map('quote', $columns)).') VALUES ('.implode(', ', array_fill(0, count($columns), '?')).')');
        foreach (connect($from)->query('SELECT * FROM '.quote($table)) as $row) {
            $values = array_values($row);
            foreach ($values as $i => $v) {
                if (is_resource($v)) {
                    $insert->bindValue($i + 1, stream_get_contents($v), PDO::PARAM_LOB);
                } elseif (is_bool($v)) {
                    $insert->bindValue($i + 1, $v, PDO::PARAM_BOOL);
                } elseif ($v === null) {
                    $insert->bindValue($i + 1, null, PDO::PARAM_NULL);
                } else {
                    $insert->bindValue($i + 1, $v);
                }
            }
            $insert->execute();
        }
    }
    foreach (connect($from)->query('SELECT sequencename, last_value FROM pg_sequences WHERE schemaname = \'public\'') as $sequence) {
        $name = quote($sequence['sequencename']);
        $target->exec($sequence['last_value'] === null ? "SELECT setval('$name', 1, false)" : "SELECT setval('$name', ".(int) $sequence['last_value'].', true)');
    }
    $target->commit();
}

function run_sql(string $database, string $sql)
{
    global $pg;
    $pdo = connect($database);
    if ($pg) {
        $pdo->exec($sql);
        $owned = "SELECT s.relname, t.relname, a.attname FROM pg_class s JOIN pg_depend d ON d.objid = s.oid JOIN pg_class t ON d.refobjid = t.oid JOIN pg_attribute a ON a.attrelid = t.oid AND a.attnum = d.refobjsubid WHERE s.relkind = 'S'";
        foreach ($pdo->query($owned)->fetchAll(PDO::FETCH_NUM) as [$sequence, $table, $column]) {
            $max = '(SELECT MAX('.quote($column).') FROM '.quote($table).')';
            $pdo->query("SELECT setval('".quote($sequence)."', COALESCE($max, 1), $max IS NOT NULL)");
        }
        return null;
    }
    $mode = $pdo->query('SELECT @@SESSION.sql_mode')->fetchColumn();
    $pdo->exec("SET SESSION sql_mode = CONCAT(@@SESSION.sql_mode, ',NO_BACKSLASH_ESCAPES')");
    try {
        $statement = $pdo->query($sql);
        do {
        } while ($statement->nextRowset());
    } finally {
        $pdo->exec('SET SESSION sql_mode = '.$pdo->quote($mode));
    }
    return null;
}

function first(string $database, string $table, string $column)
{
    $columns = columns($database, $table);
    if (!in_array($column, $columns, true)) {
        return null;
    }
    $order = in_array('id', $columns, true) ? ' ORDER BY '.quote('id') : '';
    $value = connect($database)->query('SELECT '.quote($column).' FROM '.quote($table).$order.' LIMIT 1')->fetchColumn();
    return $value === false ? null : value($value);
}

while (($line = fgets(STDIN)) !== false) {
    $request = json_decode($line, true);
    try {
        $result = match ($request['op']) {
            'create' => create($request['database']),
            'exists' => exists($request['database']),
            'copy' => $pg ? copy_pgsql($request['from'], $request['to']) : copy_mysql($request['from'], $request['to']),
            'exec' => run_sql($request['database'], $request['sql']),
            'snapshot' => snapshot($request['database'], $request['ignored']),
            'first' => first($request['database'], $request['table'], $request['column']),
        };
        $response = ['result' => $result];
    } catch (Throwable $e) {
        $response = ['error' => get_class($e).': '.$e->getMessage()];
    }
    echo json_encode($response, JSON_INVALID_UTF8_SUBSTITUTE | JSON_PRESERVE_ZERO_FRACTION), "\n";
    flush();
}
