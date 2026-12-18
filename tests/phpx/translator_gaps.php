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
        ];
    }

    private static ?GapBag $bag = null;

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
}
