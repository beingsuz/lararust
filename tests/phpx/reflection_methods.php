<?php

namespace Cases;

#[\Attribute(\Attribute::TARGET_METHOD)]
class RfExposed
{
    public function __construct(public string $as = '')
    {
    }
}

#[\Attribute(\Attribute::TARGET_METHOD)]
class RfOnEvent extends RfExposed
{
}

#[\Attribute(\Attribute::TARGET_PARAMETER)]
class RfInject
{
    public function __construct(public string $key)
    {
    }
}

interface RfShape
{
    public function area(): float;
}

interface RfNamed
{
}

interface RfTagged
{
}

trait RfDescribes
{
    public function describe(): string
    {
        return 'shape';
    }

    public function area(): float
    {
        return 0.0;
    }
}

abstract class RfBaseShape implements RfShape
{
    abstract protected function sides(): int;

    public function name(): string
    {
        return 'base';
    }

    private function hidden()
    {
    }

    public static function make(...$args): static
    {
        return new static(...$args);
    }

    final public function sealed(): void
    {
    }
}

final class RfSquare extends RfBaseShape
{
    use RfDescribes;

    public function __construct(protected float $size = 2.0)
    {
    }

    protected function sides(): int
    {
        return 4;
    }

    #[RfOnEvent('resized')]
    public function resize(#[RfInject('scale')] float $factor, int &$count = 0, RfNamed&RfTagged ...$rest): static
    {
        $this->size *= $factor;
        $count++;
        return $this;
    }

    #[RfExposed]
    public function name(): string
    {
        return 'square';
    }

    public function combine(int|string|null $a, ?RfSquare $b = null, self|false $c = false, RfShape|array $d = [], mixed $e = null, string $f = RfSquare::LABEL): ?string
    {
        return is_null($a) ? null : (string) $a . $f;
    }

    public const LABEL = 'sq';
}

class RfMethodCase
{
    public function run()
    {
        $rc = new \ReflectionClass(RfSquare::class);
        $list = fn ($methods) => array_map(fn ($m) => $m->getName() . '@' . $m->getDeclaringClass()->getShortName(), $methods);
        $modifiers = [];
        foreach ($rc->getMethods() as $method) {
            $modifiers[$method->getName()] = [$method->getModifiers(), $method->isPublic(), $method->isProtected(), $method->isPrivate(), $method->isStatic(), $method->isFinal(), $method->isAbstract()];
        }
        $exposed = [];
        foreach ($rc->getMethods() as $method) {
            foreach ($method->getAttributes(RfExposed::class, \ReflectionAttribute::IS_INSTANCEOF) as $attribute) {
                $exposed[] = [$method->getName(), $attribute->getName(), $attribute->newInstance()->as];
            }
        }
        $resize = $rc->getMethod('resize');
        $params = [];
        foreach ($resize->getParameters() as $parameter) {
            $type = $parameter->getType();
            $params[] = [
                $parameter->getName(),
                $parameter->getPosition(),
                (string) $parameter,
                $parameter->isOptional(),
                $parameter->isDefaultValueAvailable(),
                $parameter->isVariadic(),
                $parameter->isPassedByReference(),
                $parameter->allowsNull(),
                get_class($type),
                $type instanceof \ReflectionIntersectionType ? array_map(fn ($t) => $t->getName(), $type->getTypes()) : $type->getName(),
                array_map(fn ($a) => [$a->getName(), $a->getArguments(), $a->getTarget()], $parameter->getAttributes()),
                $parameter->getDeclaringClass()->getName(),
                $parameter->getDeclaringFunction()->getName(),
            ];
        }
        $types = [];
        foreach ($rc->getMethod('combine')->getParameters() as $parameter) {
            $type = $parameter->getType();
            $types[] = [
                (string) $type,
                get_class($type),
                $type->allowsNull(),
                $type instanceof \ReflectionUnionType ? array_map(fn ($t) => [$t->getName(), $t->isBuiltin()], $type->getTypes()) : [$type->getName(), $type->isBuiltin()],
                $parameter->isDefaultValueAvailable() ? $parameter->getDefaultValue() : 'none',
                $parameter->getName() === 'f' ? '' : (string) $parameter,
            ];
        }
        $square = RfSquare::make(3.0);
        $count = 0;
        $closure = $resize->getClosure($square);
        $invoked = $rc->getMethod('combine')->invokeArgs($square, ['a' => 5, 'f' => '!']);
        $sides = $rc->getMethod('sides');
        $sides->setAccessible(true);
        $missing = null;
        try {
            $rc->getMethod('nope');
        } catch (\ReflectionException $e) {
            $missing = $e->getMessage();
        }
        $ctor = $rc->getConstructor();
        $staticReturn = $rc->getMethod('resize')->getReturnType();
        return [
            $list($rc->getMethods()),
            $list($rc->getMethods(\ReflectionMethod::IS_PUBLIC)),
            $list($rc->getMethods(\ReflectionMethod::IS_STATIC | \ReflectionMethod::IS_FINAL)),
            $list((new \ReflectionClass(RfBaseShape::class))->getMethods(\ReflectionMethod::IS_ABSTRACT)),
            $modifiers,
            $exposed,
            $params,
            $types,
            $closure(2.0) === $square,
            $invoked,
            $sides->invoke($square),
            $missing,
            [$ctor->getName(), $ctor->getNumberOfParameters(), $ctor->getNumberOfRequiredParameters(), $ctor->getParameters()[0]->isPromoted()],
            [(string) $staticReturn, $staticReturn->isBuiltin()],
            $rc->hasMethod('DESCRIBE'),
            $rc->hasMethod('hidden'),
            (new \ReflectionMethod(RfBaseShape::class, 'hidden'))->isPrivate(),
            (new \ReflectionMethod(RfSquare::class, 'describe'))->getDeclaringClass()->getShortName(),
            $rc->isFinal(),
            $rc->isAbstract(),
            (new \ReflectionClass(RfBaseShape::class))->isAbstract(),
            (new \ReflectionClass(RfShape::class))->isAbstract(),
            (new \ReflectionClass(RfBaseShape::class))->isInstantiable(),
            $rc->getModifiers(),
            (new \ReflectionClass(RfBaseShape::class))->getModifiers(),
            $rc->getInterfaceNames(),
            $rc->getParentClass()->getName(),
            $rc->isSubclassOf(RfShape::class),
            $rc->implementsInterface(RfShape::class),
            (new \ReflectionClass(RfShape::class))->getMethods()[0]->getModifiers(),
            $resize->getNumberOfRequiredParameters(),
            $resize->isVariadic(),
        ];
    }
}
