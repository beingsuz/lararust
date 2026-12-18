<?php

namespace Cases;

if (!class_exists('Cases\Conditional')) {
    class Conditional
    {
        public function hi()
        {
            return 'conditional';
        }
    }
}

class SyntaxBatch
{
    public $drop = 'x';

    public function run()
    {
        $i = 0;
        $seen = [];
        do {
            $i++;
            if ($i === 2) {
                continue;
            }
            $seen[] = $i;
        } while ($i < 4);
        ['name' => $name, 'age' => $age] = ['age' => 36, 'name' => 'Ada'];
        [, $second] = [1, 2];
        $flags = 6;
        $flags ^= 3;
        $shift = 1;
        $shift <<= 4;
        $shift >>= 1;
        for ($a = 0, $b = 10; $a < 3; $a++, $b--) {
        }
        $GLOBALS_test = $this->counter() + $this->counter();
        unset($this->drop);
        ob_start();
        $printed = print 'p';
        return [$seen, $name, $age, $second, $flags, $shift, $a, $b, $GLOBALS_test, isset($this->drop), (new Conditional())->hi(), $printed];
    }

    private function counter()
    {
        global $hits;
        $hits = ($hits ?? 0) + 1;
        return $hits;
    }
}
