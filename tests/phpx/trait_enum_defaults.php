<?php

namespace Cases;

enum TraitLevel: int
{
    case Debug = 100;
    case Info = 200;

    public static function fromName(string $name): self
    {
        return constant(self::class . '::' . $name);
    }
}

trait ParsesLevels
{
    protected $levels = [
        'debug' => TraitLevel::Debug,
        'info' => TraitLevel::Info,
    ];

    protected function level(array $config)
    {
        $level = $config['level'] ?? 'debug';
        if (isset($this->levels[$level])) {
            return $this->levels[$level];
        }
        return null;
    }
}

class LevelUser
{
    use ParsesLevels;

    public function pick($name)
    {
        return $this->level(['level' => $name]);
    }
}

class TraitEnumDefaults
{
    public function run()
    {
        $u = new LevelUser();
        $l = $u->pick('info');
        $named = TraitLevel::fromName('Debug');
        return [$l instanceof TraitLevel, $l->value, $l->name, $named->value, $u->pick('x')];
    }
}
