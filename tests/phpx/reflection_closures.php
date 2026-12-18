<?php

namespace Cases;

class RfRequest
{
    public function __construct(public string $path = '/home')
    {
    }
}

class RfUser
{
    public string $name = 'ada';
}

class RfMiniContainer
{
    private array $instances = [];

    public function instance(string $abstract, object $value): void
    {
        $this->instances[$abstract] = $value;
    }

    public function call(callable $callback, array $parameters = [])
    {
        $reflector = is_array($callback)
            ? new \ReflectionMethod($callback[0], $callback[1])
            : new \ReflectionFunction($callback);
        $dependencies = [];
        foreach ($reflector->getParameters() as $parameter) {
            $name = $parameter->getName();
            $type = $parameter->getType();
            if (array_key_exists($name, $parameters)) {
                $dependencies[] = $parameters[$name];
            } elseif ($type instanceof \ReflectionNamedType && !$type->isBuiltin()) {
                $dependencies[] = $this->instances[$type->getName()] ?? new ($type->getName())();
            } elseif ($parameter->isVariadic()) {
                break;
            } elseif ($parameter->isDefaultValueAvailable()) {
                $dependencies[] = $parameter->getDefaultValue();
            } elseif ($type !== null && $parameter->allowsNull()) {
                $dependencies[] = null;
            } else {
                throw new \RuntimeException("Unresolvable dependency resolving [$parameter]");
            }
        }
        return $callback(...$dependencies);
    }

    public function classFor($callback)
    {
        if (is_callable($callback) && !($reflector = new \ReflectionFunction($callback(...)))->isAnonymous()) {
            return $reflector->getClosureScopeClass()->name ?? false;
        }
        return false;
    }
}

class RfController
{
    public string $prefix = 'ctl';

    public function show(RfRequest $request, string $id = 'none'): string
    {
        return $this->prefix . ':' . $request->path . ':' . $id;
    }

    public function closure()
    {
        return fn (RfUser $user, int $times = 2): string => str_repeat($user->name, $times) . $this->prefix;
    }

    public static function staticClosure()
    {
        return static function (?RfUser $user, string ...$tags) {
            return [$user, $tags];
        };
    }

    public const SUFFIX = '!';
}

class RfClosureCase
{
    public function run()
    {
        $container = new RfMiniContainer();
        $container->instance(RfRequest::class, new RfRequest('/users'));
        $controller = new RfController();
        $plain = function (RfRequest $request, $extra = [1, 2], ?string $note = null, string $suffix = RfController::SUFFIX) {
            return $request->path . json_encode($extra) . ($note ?? 'null') . $suffix;
        };
        $reflected = new \ReflectionFunction($plain);
        $byRef = function (array &$list, int|string $key) {
            $list[] = $key;
        };
        $arrow = $controller->closure();
        $arrowReflection = new \ReflectionFunction($arrow);
        $static = RfController::staticClosure();
        $staticReflection = new \ReflectionFunction($static);
        $firstClass = $controller->show(...);
        $firstClassReflection = new \ReflectionFunction($firstClass);
        $named = strlen(...);
        $describe = fn ($p) => [$p->getName(), (string) $p->getType(), $p->isOptional(), $p->allowsNull(), $p->isDefaultValueAvailable() ? $p->getDefaultValue() : 'none', $p->getDeclaringClass()?->getShortName()];
        $failure = null;
        try {
            $container->call(fn (int $required) => $required);
        } catch (\RuntimeException $e) {
            $failure = $e->getMessage();
        }
        return [
            $container->call($plain),
            $container->call($plain, ['note' => 'n']),
            $container->call([$controller, 'show'], ['id' => '7']),
            $container->call($arrow),
            $container->call($arrow, ['times' => 1]),
            $container->call($firstClass),
            $failure,
            array_map($describe, $reflected->getParameters()),
            array_map($describe, $arrowReflection->getParameters()),
            array_map($describe, $staticReflection->getParameters()),
            array_map($describe, $firstClassReflection->getParameters()),
            [$reflected->getNumberOfParameters(), $reflected->getNumberOfRequiredParameters(), $reflected->isVariadic(), $reflected->hasReturnType()],
            [(string) $arrowReflection->getReturnType(), $arrowReflection->isStatic(), $arrowReflection->getClosureThis() === $controller, $arrowReflection->getClosureScopeClass()->getName()],
            [$staticReflection->isStatic(), $staticReflection->getClosureThis(), $staticReflection->isVariadic(), $staticReflection->getClosureScopeClass()?->getName()],
            [$reflected->getClosureThis() === $this, $reflected->getClosureScopeClass()->getName(), $reflected->isClosure(), $reflected->isAnonymous()],
            [$firstClassReflection->getName(), $firstClassReflection->isAnonymous(), $firstClassReflection->getClosureThis() === $controller, $firstClassReflection->getClosureScopeClass()->getName()],
            [(new \ReflectionFunction($named))->getName(), (new \ReflectionFunction($named))->isAnonymous()],
            $container->classFor([$controller, 'show']),
            $container->classFor($plain),
            $container->classFor('strlen'),
            array_map(fn ($p) => [$p->getName(), $p->isPassedByReference(), (string) $p->getType()], (new \ReflectionFunction($byRef))->getParameters()),
            $reflected->invoke(new RfRequest('/x'), 'e'),
            $reflected->invokeArgs([new RfRequest('/y'), 'suffix' => '?']),
            (new \ReflectionFunction(\Closure::fromCallable([$controller, 'show'])))->getNumberOfParameters(),
            (new \ReflectionFunction('strlen'))->getName(),
            (string) $reflected->getParameters()[0],
        ];
    }
}
