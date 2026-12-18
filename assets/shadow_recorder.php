<?php

namespace App\Lararust;

use Closure;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Events\QueryExecuted;
use Illuminate\Http\Client\Events\ConnectionFailed;
use Illuminate\Http\Client\Events\ResponseReceived;
use Illuminate\Http\Request;
use Illuminate\Support\Collection;
use Illuminate\Support\Facades\Auth;
use Illuminate\Support\Facades\Event;
use Illuminate\Support\Facades\Log;
use ReflectionClass;
use ReflectionIntersectionType;
use ReflectionMethod;
use ReflectionNamedType;
use ReflectionType;
use ReflectionUnionType;
use stdClass;
use Throwable;

require_once __DIR__ . '/normalize.php';

class ShadowRecorder
{
    private const SECRET_NAME = '/pass|secret|key|token|credential|private|auth|signature/i';

    private const SENSITIVE_HEADER = '/authorization|cookie|api-key|token|secret|signature/i';

    private static ?array $settings = null;

    private static int|false $settingsTime = false;

    private static array $shadows = [];

    private static int $depth = 0;

    private static ?stdClass $session = null;

    private static bool $listening = false;

    private static bool $warned = false;

    public static function instantiate(string $class, $config)
    {
        $target = $class;
        try {
            $target = self::shadowClass(ltrim($class, '\\')) ?? $class;
        } catch (Throwable $e) {
            self::warn($e);
        }

        return new $target($config);
    }

    public static function around(object $extension, string $method, array $args, Closure $call)
    {
        if (self::$depth > 0) {
            return $call();
        }
        self::$depth++;
        $session = null;
        try {
            $session = self::begin($extension, $method, $args);
        } catch (Throwable $e) {
            self::warn($e);
        }
        self::$session = $session;
        try {
            $result = $call();
        } catch (Throwable $thrown) {
            self::$session = null;
            self::$depth--;
            self::finish($session, null, $thrown);
            throw $thrown;
        }
        self::$session = null;
        self::$depth--;
        self::finish($session, $result, null);

        return $result;
    }

    public static function settingsPath(): string
    {
        return storage_path('app/lararust-shadow/settings.json');
    }

    private static function settings(): array
    {
        $path = self::settingsPath();
        $time = @filemtime($path);
        if (self::$settings === null || $time !== self::$settingsTime) {
            self::$settingsTime = $time;
            self::$settings = ['extensions' => []];
            if ($time !== false) {
                $decoded = json_decode((string) @file_get_contents($path), true);
                if (is_array($decoded)) {
                    self::$settings = $decoded + self::$settings;
                }
            }
        }

        return self::$settings;
    }

    private static function shadowClass(string $class): ?string
    {
        $name = substr($class, (int) strrpos($class, '\\') + 1);
        if (!in_array($name, (array) (self::settings()['extensions'] ?? []), true) || !class_exists($class)) {
            return null;
        }
        if (!array_key_exists($class, self::$shadows)) {
            self::$shadows[$class] = null;
            self::$shadows[$class] = self::define($class);
        }

        return self::$shadows[$class];
    }

    private static function define(string $class): ?string
    {
        $reflection = new ReflectionClass($class);
        if ($reflection->isFinal() || $reflection->isAbstract()) {
            return null;
        }
        $namespace = 'Lararust\\Shadow\\' . str_replace('\\', '_', $reflection->getNamespaceName());
        $short = $reflection->getShortName();
        if (!class_exists($namespace . '\\' . $short, false)) {
            $methods = '';
            foreach ($reflection->getMethods(ReflectionMethod::IS_PUBLIC) as $method) {
                if (self::recordable($method)) {
                    $methods .= self::override($method) . "\n";
                }
            }
            eval('namespace ' . $namespace . '; class ' . $short . ' extends \\' . $class . " {\n" . $methods . '}');
        }

        return $namespace . '\\' . $short;
    }

    private static function recordable(ReflectionMethod $method): bool
    {
        if ($method->isStatic() || $method->isFinal() || $method->isAbstract() || $method->isConstructor() || $method->returnsReference()) {
            return false;
        }
        if (str_starts_with($method->getName(), '__') || in_array($method->getName(), ['config', 'boot'], true)) {
            return false;
        }
        if (!str_starts_with($method->getDeclaringClass()->getName(), 'Paymenter\\Extensions\\')) {
            return false;
        }
        foreach ($method->getParameters() as $parameter) {
            if ($parameter->isPassedByReference()) {
                return false;
            }
        }
        $type = $method->getReturnType();

        return !($type instanceof ReflectionNamedType && $type->getName() === 'never');
    }

    private static function override(ReflectionMethod $method): string
    {
        $name = $method->getName();
        $type = self::typeName($method->getReturnType(), $method->getDeclaringClass());
        $call = '\\' . self::class . '::around($this, ' . var_export($name, true) . ', $args, fn () => parent::' . $name . '(...$args))';
        if ($type === 'void') {
            return 'public function ' . $name . '(...$args): void { ' . $call . '; }';
        }

        return 'public function ' . $name . '(...$args)' . ($type === '' ? '' : ': ' . $type) . ' { return ' . $call . '; }';
    }

    private static function typeName(?ReflectionType $type, ReflectionClass $declaring): string
    {
        if ($type === null) {
            return '';
        }
        if ($type instanceof ReflectionNamedType) {
            $name = $type->getName();
            $lower = strtolower($name);
            if ($lower === 'self') {
                $name = '\\' . $declaring->getName();
            } elseif ($lower === 'parent') {
                $name = '\\' . $declaring->getParentClass()->getName();
            } elseif (!$type->isBuiltin() && $lower !== 'static') {
                $name = '\\' . $name;
            }
            $nullable = $type->allowsNull() && !in_array($lower, ['mixed', 'null'], true);

            return ($nullable ? '?' : '') . $name;
        }
        $parts = [];
        foreach ($type->getTypes() as $inner) {
            $text = self::typeName($inner, $declaring);
            $parts[] = $inner instanceof ReflectionIntersectionType ? '(' . $text . ')' : $text;
        }

        return implode($type instanceof ReflectionUnionType ? '|' : '&', $parts);
    }

    private static function begin(object $extension, string $method, array $args): stdClass
    {
        self::listen();
        $session = new stdClass;
        $session->started = microtime(true);
        $session->rows = [];
        $session->created = [];
        $session->writes = [];
        $session->http = [];
        $session->issues = [];
        $now = now();
        $original = get_parent_class($extension);
        $session->record = [
            'version' => 1,
            'extension' => class_basename($original),
            'class' => $original,
            'method' => $method,
            'now' => $now->format('Y-m-d H:i:s'),
            'now_utc' => $now->copy()->utc()->format('Y-m-d H:i:s'),
            'config' => property_exists($extension, 'config') && is_array($extension->config) ? $extension->config : [],
            'auth' => self::authId(),
            'args' => [],
        ];
        $seen = [];
        foreach ($args as $key => $arg) {
            $session->record['args'][$key] = self::argument($arg, $session, $seen);
        }

        return $session;
    }

    private static function authId()
    {
        try {
            return Auth::hasUser() ? Auth::id() : null;
        } catch (Throwable) {
            return null;
        }
    }

    private static function argument($value, stdClass $session, array &$seen)
    {
        if ($value instanceof Model) {
            self::modelRows($value, $session, $seen);

            return ['__model' => get_class($value), 'id' => $value->getKey()];
        }
        if ($value instanceof Request) {
            $headers = [];
            foreach ($value->headers->all() as $name => $values) {
                $headers[$name] = implode(', ', $values);
            }

            return ['__request' => [
                'method' => $value->getMethod(),
                'uri' => $value->getRequestUri(),
                'query' => $value->query->all(),
                'params' => $value->request->all(),
                'headers' => $headers,
                'content' => $value->getContent(),
            ]];
        }
        if (is_array($value)) {
            $out = [];
            foreach ($value as $key => $item) {
                $out[$key] = self::argument($item, $session, $seen);
            }

            return $out;
        }
        if (is_object($value)) {
            $session->issues[] = 'argument of class ' . get_class($value);

            return ['__class' => get_class($value)];
        }

        return $value;
    }

    private static function modelRows(Model $model, stdClass $session, array &$seen): void
    {
        $id = spl_object_id($model);
        if (isset($seen[$id])) {
            return;
        }
        $seen[$id] = true;
        if ($model->exists) {
            self::row($model, $session, $model->getRawOriginal());
        }
        foreach ($model->getRelations() as $relation) {
            $items = $relation instanceof Collection ? $relation->all() : [$relation];
            foreach ($items as $item) {
                if ($item instanceof Model) {
                    self::modelRows($item, $session, $seen);
                }
            }
        }
    }

    private static function rowKey(Model $model): string
    {
        return $model->getTable() . '#' . json_encode($model->getKey() ?? $model->getAttributes());
    }

    private static function row(Model $model, stdClass $session, array $attributes): void
    {
        $key = self::rowKey($model);
        if (!isset($session->rows[$key])) {
            $session->rows[$key] = ['table' => $model->getTable(), 'key' => $model->getKeyName(), 'id' => $model->getKey(), 'row' => $attributes];
        }
    }

    private static function listen(): void
    {
        if (self::$listening) {
            return;
        }
        self::$listening = true;
        Event::listen('eloquent.retrieved: *', function ($event, $payload) {
            $model = $payload[0] ?? null;
            if (self::$session !== null && $model instanceof Model) {
                self::guard(fn () => self::row($model, self::$session, $model->getAttributes()));
            }
        });
        Event::listen('eloquent.created: *', function ($event, $payload) {
            $model = $payload[0] ?? null;
            if (self::$session !== null && $model instanceof Model) {
                self::guard(function () use ($model) {
                    self::$session->created[self::rowKey($model)] = true;
                });
            }
        });
        Event::listen(QueryExecuted::class, function (QueryExecuted $query) {
            if (self::$session !== null) {
                self::guard(fn () => self::write($query));
            }
        });
        Event::listen(ResponseReceived::class, function (ResponseReceived $event) {
            if (self::$session !== null) {
                self::guard(fn () => self::response($event));
            }
        });
        Event::listen(ConnectionFailed::class, function (ConnectionFailed $event) {
            if (self::$session !== null) {
                self::guard(function () use ($event) {
                    self::$session->issues[] = 'connection failed: ' . $event->exception->getMessage();
                    self::$session->http[] = ['request' => self::capped(lararust_http_request($event->request)), 'response' => null];
                });
            }
        });
    }

    private static function guard(Closure $callback): void
    {
        try {
            $callback();
        } catch (Throwable $e) {
            self::warn($e);
        }
    }

    private static function write(QueryExecuted $query): void
    {
        $sql = ltrim($query->sql);
        if (preg_match('/^(select|pragma|show|explain|with)\b/i', $sql)) {
            return;
        }
        $write = ['sql' => $query->sql, 'bindings' => $query->connection->prepareBindings($query->bindings), 'connection' => $query->connectionName];
        if (preg_match('/^insert\b/i', $sql)) {
            try {
                $id = $query->connection->getPdo()->lastInsertId();
                $write['insert_id'] = is_numeric($id) ? (int) $id : $id;
            } catch (Throwable) {
            }
        }
        self::$session->writes[] = $write;
    }

    private static function capped(array $request): array
    {
        $limit = (int) (self::settings()['max_body_bytes'] ?? 262144);
        if (is_string($request['body'] ?? null) && strlen($request['body']) > $limit) {
            self::$session->issues[] = 'request body over ' . $limit . ' bytes';
            $request['body'] = substr($request['body'], 0, $limit);
        }

        return $request;
    }

    private static function response(ResponseReceived $event): void
    {
        $limit = (int) (self::settings()['max_body_bytes'] ?? 262144);
        $body = $event->response->body();
        if (strlen($body) > $limit) {
            self::$session->issues[] = 'response body over ' . $limit . ' bytes';
            $body = substr($body, 0, $limit);
        }
        $headers = [];
        foreach ($event->response->headers() as $name => $values) {
            $headers[strtolower($name)] = implode(', ', (array) $values);
        }
        self::$session->http[] = [
            'request' => self::capped(lararust_http_request($event->request)),
            'response' => ['status' => $event->response->status(), 'headers' => $headers, 'body' => $body],
        ];
    }

    private static function finish(?stdClass $session, $result, ?Throwable $thrown): void
    {
        if ($session === null) {
            return;
        }
        try {
            $record = $session->record;
            $ended = now();
            $record['ended'] = $ended->format('Y-m-d H:i:s');
            $record['ended_utc'] = $ended->copy()->utc()->format('Y-m-d H:i:s');
            $record['duration_ms'] = (int) round((microtime(true) - $session->started) * 1000);
            $record['outcome'] = $thrown !== null
                ? ['exception' => ['class' => get_class($thrown), 'message' => $thrown->getMessage()]]
                : ['result' => lararust_normalize($result)];
            $record['http'] = $session->http;
            $record['writes'] = $session->writes;
            $rows = [];
            foreach ($session->rows as $key => $row) {
                if (!isset($session->created[$key])) {
                    $rows[] = $row;
                }
            }
            $record['rows'] = $rows;
            $record['issues'] = $session->issues;
            self::store(self::redact($record));
        } catch (Throwable $e) {
            self::warn($e);
        }
    }

    private static function redact(array $record): array
    {
        $salt = (string) config('app.key');
        $replace = [];
        foreach ($record['config'] as $name => $value) {
            if (!is_string($value) || strlen($value) < 4 || !preg_match(self::SECRET_NAME, (string) $name)) {
                continue;
            }
            $placeholder = 'lararust-secret-' . substr(hash_hmac('sha256', $value, $salt), 0, 16);
            foreach ([$value, rawurlencode($value), urlencode($value), substr((string) json_encode($value), 1, -1), base64_encode($value)] as $form) {
                if ($form !== '') {
                    $replace[$form] = $placeholder;
                }
            }
        }
        if ($replace !== []) {
            $record = self::scrub($record, $replace);
        }
        foreach ($record['http'] as $i => $exchange) {
            foreach (['request', 'response'] as $side) {
                if (isset($exchange[$side]['headers'])) {
                    $record['http'][$i][$side]['headers'] = self::redactHeaders((array) $exchange[$side]['headers']);
                }
            }
        }
        foreach ($record['args'] as $i => $arg) {
            if (is_array($arg) && isset($arg['__request']['headers'])) {
                $record['args'][$i]['__request']['headers'] = self::redactHeaders($arg['__request']['headers']);
            }
        }

        return $record;
    }

    private static function redactHeaders(array $headers): object
    {
        foreach ($headers as $name => $value) {
            if (preg_match(self::SENSITIVE_HEADER, (string) $name)) {
                $headers[$name] = '[redacted]';
            }
        }

        return (object) $headers;
    }

    private static function scrub($value, array $replace)
    {
        if (is_string($value)) {
            return strtr($value, $replace);
        }
        if (is_array($value)) {
            foreach ($value as $key => $item) {
                $value[$key] = self::scrub($item, $replace);
            }
        }
        if ($value instanceof stdClass) {
            foreach (get_object_vars($value) as $key => $item) {
                $value->{$key} = self::scrub($item, $replace);
            }
        }

        return $value;
    }

    private static function store(array $record): void
    {
        $settings = self::settings();
        $root = dirname(self::settingsPath()) . '/recordings';
        $dir = $root . '/' . preg_replace('/[^A-Za-z0-9_-]/', '', (string) $record['extension']);
        if (!is_dir($dir) && !@mkdir($dir, 0770, true) && !is_dir($dir)) {
            return;
        }
        $flags = JSON_UNESCAPED_SLASHES | JSON_PARTIAL_OUTPUT_ON_ERROR | JSON_INVALID_UTF8_SUBSTITUTE;
        $json = json_encode($record, $flags);
        $max = (int) ($settings['max_record_bytes'] ?? 1048576);
        if ($json === false) {
            return;
        }
        if (strlen($json) > $max) {
            $record = array_intersect_key($record, array_flip(['version', 'extension', 'class', 'method', 'now', 'ended', 'duration_ms', 'issues']));
            $record['issues'][] = 'recording over ' . $max . ' bytes';
            $json = json_encode($record, $flags);
        }
        $name = $dir . '/' . date('Ymd-His') . '-' . bin2hex(random_bytes(4)) . '.json';
        if (@file_put_contents($name . '.tmp', $json, LOCK_EX) !== false) {
            @rename($name . '.tmp', $name);
        }
        self::rotate($root, (int) ($settings['max_total_bytes'] ?? 67108864), (int) ($settings['max_files'] ?? 2000));
    }

    private static function rotate(string $root, int $maxBytes, int $maxFiles): void
    {
        $files = [];
        $total = 0;
        foreach (glob($root . '/*/*.json') ?: [] as $file) {
            $size = (int) @filesize($file);
            $files[] = [$file, (int) @filemtime($file), $size];
            $total += $size;
        }
        if (count($files) <= $maxFiles && $total <= $maxBytes) {
            return;
        }
        usort($files, fn ($a, $b) => [$a[1], $a[0]] <=> [$b[1], $b[0]]);
        $count = count($files);
        foreach ($files as [$file, , $size]) {
            if ($count <= $maxFiles && $total <= $maxBytes) {
                break;
            }
            @unlink($file);
            $count--;
            $total -= $size;
        }
    }

    private static function warn(Throwable $e): void
    {
        if (self::$warned) {
            return;
        }
        self::$warned = true;
        try {
            Log::warning('lararust shadow recorder disabled for this call: ' . $e->getMessage());
        } catch (Throwable) {
        }
    }
}
