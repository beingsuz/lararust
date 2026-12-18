<?php

namespace Cases;

#[\Attribute]
class Meta
{
    public function __construct(public string $name, public string $version = '1.0', public ?string $author = null)
    {
    }
}

interface Logger
{
}

class FileLogger implements Logger
{
    public $path = '/tmp/log';
}

class Mailer
{
    public function __construct(public FileLogger $logger, public int $retries = 3, ?string $from = null)
    {
    }

    public static function make(string $to, int ...$ids): string
    {
        return $to . count($ids);
    }
}

#[Meta(name: 'Demo', author: 'ada')]
class Plugin
{
}

class Container
{
    public function build(string $class)
    {
        $reflector = new \ReflectionClass($class);
        $constructor = $reflector->getConstructor();
        if ($constructor === null) {
            return new $class();
        }
        $deps = [];
        foreach ($constructor->getParameters() as $param) {
            $type = $param->getType();
            if ($type !== null && !$type->isBuiltin()) {
                $deps[] = $this->build($type->getName());
            } elseif ($param->isDefaultValueAvailable()) {
                $deps[] = $param->getDefaultValue();
            } else {
                $deps[] = null;
            }
        }
        return $reflector->newInstanceArgs($deps);
    }
}

class ReflectionCase
{
    public function run()
    {
        $mailer = (new Container())->build(Mailer::class);
        $method = new \ReflectionMethod(Mailer::class, 'make');
        $params = array_map(fn ($p) => [$p->getName(), (string) $p->getType(), $p->isVariadic(), $p->isOptional()], $method->getParameters());
        $attr = (new \ReflectionClass(Plugin::class))->getAttributes(Meta::class)[0];
        $meta = $attr->newInstance();
        $rc = new \ReflectionClass(FileLogger::class);
        return [
            $mailer->logger->path,
            $mailer->retries,
            $params,
            $method->isStatic(),
            (string) $method->getReturnType(),
            $attr->getName(),
            $attr->getArguments(),
            [$meta->name, $meta->version, $meta->author],
            $rc->implementsInterface(Logger::class),
            $rc->getShortName(),
            $rc->isInstantiable(),
            (new \ReflectionClass(Logger::class))->isInterface(),
            $method->invoke(null, 'x', 1, 2),
        ];
    }
}
