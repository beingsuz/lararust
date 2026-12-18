<?php

namespace Cases;

const LIMITS = ['low' => 1, 'high' => 9];

class GapBag implements \ArrayAccess
{
    public array $items = [];

    public function offsetExists($offset): bool
    {
        return isset($this->items[$offset]);
    }

    public function offsetGet($offset): mixed
    {
        return $this->items[$offset];
    }

    public function offsetSet($offset, $value): void
    {
        if ($offset === null) {
            $this->items[] = $value;
        } else {
            $this->items[$offset] = $value;
        }
    }

    public function fill(array $values)
    {
        foreach ($values as $key => $value) {
            $this[$key] = $value;
        }
        $this[] = 'tail';
        return $this->items;
    }

    public function offsetUnset($offset): void
    {
        unset($this->items[$offset]);
    }
}

class TranslatorGaps
{
    public function run()
    {
        return [
            $this->testCommentInParentheses(),
            $this->testPushIntoCallResult(),
            $this->testNamespacedConstant(),
            $this->testForeachRefOverExpression(),
            $this->testRefIntoArrayElement(),
            $this->testArrowReturningCapturedVariable(),
            $this->testGotoRetry(),
            $this->testGotoForward(),
            $this->testGeneratorClosure(),
            $this->testThisOffsetSet(),
            [@file_get_contents('/nonexistent/lararust'), @file('/nonexistent/lararust')],
            $this->testRefBuiltins(),
            $this->variadicInfo(1, 'two', 3),
            $this->gotoIntoBranch(5),
            $this->gotoIntoBranch(0),
            $this->gotoIntoEarlierBranch(['https' => true]),
            $this->gotoIntoEarlierBranch([]),
            $this->staticReferences(),
            iterator_to_array((static fn () => yield from ['a' => 1, 'b' => 2])()),
            $this->globals(),
            $this->destructureArrayAccess(),
            [$this::class, (new GapBag())::class, ChildCalled::class],
            ChildCalled::who(),
        ];
    }

    private static ?GapBag $bag = null;

    protected static $defaults = ['a' => 1];

    protected static $perInstance = [];

    private static function bag(): GapBag
    {
        return self::$bag ??= new GapBag();
    }

    public function testCommentInParentheses()
    {
        $x = 3;
        return (
            // first
            $x > 2
            // second
            && $x < 5
        );
    }

    public function testPushIntoCallResult()
    {
        self::bag()[] = 'a';
        self::bag()['k'] = 'b';
        return self::bag()->items;
    }

    public function testNamespacedConstant()
    {
        return [LIMITS['high'], \Cases\LIMITS['low'], PHP_INT_SIZE];
    }

    public function testForeachRefOverExpression()
    {
        $maps = null;
        $out = [];
        foreach ($maps ?? [1, 2] as &$m) {
            $out[] = $m * 2;
        }
        return $out;
    }

    public function testRefIntoArrayElement()
    {
        $value = 5;
        $data = [];
        $data['x'] = &$value;
        return $data;
    }

    public function testArrowReturningCapturedVariable()
    {
        $handler = 'h';
        $first = fn () => $handler;
        $second = fn () => $handler . '2';
        return [$first(), $second(), $handler];
    }

    public function testGotoRetry()
    {
        $attempts = 0;
        $log = [];
        beginning:
        $attempts++;
        try {
            if ($attempts < 3) {
                throw new \RuntimeException("fail $attempts");
            }
            return [$attempts, $log];
        } catch (\RuntimeException $e) {
            $log[] = $e->getMessage();
            goto beginning;
        }
    }

    public function testGotoForward()
    {
        $out = [];
        foreach ([1, 2, 3] as $i) {
            if ($i === 2) {
                goto skip;
            }
            $out[] = "a$i";
            skip:
            $out[] = "b$i";
        }
        for ($j = 0; $j < 2; $j++) {
            $out[] = "j$j";
            if ($j === 0) {
                continue;
            }
        }
        return $out;
    }

    public function testGeneratorClosure()
    {
        $limit = 3;
        $make = function ($from) use ($limit) {
            for ($i = $from; $i <= $limit; $i++) {
                yield "k$i" => $i * 10;
            }
        };
        $out = [];
        foreach ($make(1) as $k => $v) {
            $out[$k] = $v;
        }
        return $out;
    }

    public function testThisOffsetSet()
    {
        $bag = new GapBag();
        return $bag->fill(['a' => 1, 'b' => 2]);
    }

    public function testRefBuiltins()
    {
        $middlewares = ['a', 'b', 'c'];
        array_splice($middlewares, 1, 0, $middlewares[2]);
        $files = ['b' => 2, 'a' => 1, 'c' => 3];
        $name = 'files';
        usort($$name, fn ($x, $y) => $y <=> $x);
        return [$middlewares, $files];
    }

    public function variadicInfo()
    {
        return [func_num_args(), func_get_arg(1), func_get_args()];
    }

    public function gotoIntoBranch($time)
    {
        $log = [];
        $rounds = 0;
        if ($time > 3) {
            randomize:
            $log[] = "rand $time";
            $rounds++;
        } elseif ($time === 0) {
            $time = 9;
            goto randomize;
        } else {
            $log[] = 'else';
        }
        $log[] = $rounds;
        return $log;
    }

    public function gotoIntoEarlierBranch($schemes)
    {
        $log = [];
        $fallback = ['http' => true];
        if (false) {
            $log[] = 'never';
        } elseif ($schemes) {
            redirect:
            $log[] = 'redirect ' . key($schemes);
            try {
                $log[] = 'try';
            } finally {
                $log[] = 'finally';
            }
        } elseif (true) {
            try {
                if ($schemes = $fallback) {
                    goto redirect;
                }
            } finally {
                $log[] = 'inner finally';
            }
        }
        return $log;
    }

    private function &column($i)
    {
        $value = ['col' => $i];
        return $value;
    }

    public function staticReferences()
    {
        $d = &self::$defaults;
        $d['b'] = 2;
        $slot = &static::$perInstance[7];
        $slot = 'seven';
        $col = &$this->column(3);
        $me = &$this;
        $options = ['x'];
        $holder = ['options' => &$options, &$col];
        return [self::$defaults, static::$perInstance, $col, $me === $this, $holder];
    }

    public function globals()
    {
        global $GLOBALS, $lararustCounter;
        $lararustCounter = ($lararustCounter ?? 0) + 5;
        $GLOBALS['lararustOther'] = 'x';
        return [$GLOBALS['lararustCounter'], $this->readGlobal()];
    }

    private function readGlobal()
    {
        global $lararustOther;
        return $lararustOther;
    }

    public function destructureArrayAccess()
    {
        $bag = new GapBag();
        $bag[] = 'first';
        $bag[] = 'second';
        [$a, $b] = $bag;
        ['0' => $c] = $bag;
        return [$a, $b, $c];
    }
}

class ParentCalled
{
    public static function who()
    {
        $method = 'name';
        $self = new static();
        return [get_called_class(), static::class, static::$method(), self::$method(), $self::$method()];
    }

    public static function name()
    {
        return 'n:' . static::class;
    }
}

class ChildCalled extends ParentCalled
{
}
