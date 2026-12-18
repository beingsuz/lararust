<?php

namespace Cases;

enum Status: string
{
    case Active = 'active';
    case Suspended = 'suspended';

    public function label(): string
    {
        return ucfirst($this->value);
    }

    public static function fromLabel(string $label): self
    {
        return self::from(strtolower($label));
    }
}

class EnumCase
{
    public function run()
    {
        $s = Status::from('suspended');
        return [
            $s->value,
            $s->name,
            $s->label(),
            Status::tryFrom('nope'),
            Status::Active === Status::from('active'),
            count(Status::cases()),
            Status::fromLabel('Active')->name,
            $s instanceof Status,
        ];
    }
}
